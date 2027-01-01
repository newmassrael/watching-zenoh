# The zenoh-pico C ABI as one library or two

Status: reference, 2026-12-22.

The pico C ABI library (`wz-capi-pico`) carries zenoh-pico's API over a wz engine and wz's own doors.
Among those doors, the doors of the additional features are a layer over the rest, the core:

- end-to-end protection (`e2e.rs`, `e2e_sender.rs`, `e2e_receiver.rs`),
- instance keys (`instance_key.rs`, `proto_file.rs`),
- the replay cache (`replay_publisher.rs`, `replay_subscriber.rs`),
- the message catalog and its payloads (`message_catalog.rs`, `message_payload.rs`),
- the interface version the doors were built against (`additional.rs`).

Reception supervision per stream (`stream_supervision.rs`) is the core's in both forms: a session
runs the supervisor its config states (`config-e2e`), so its doors are the core's exports, and the
message catalog's door adds its rows through `zext_stream_supervisor_add`, a C door of the core.

This document says how that layer is held apart from the core, how the same sources build as one
library or as two, what crosses between the two, and how the two forms are held to one behaviour.

## 1. The layer

A door names the core only as a library linked through C could: an `extern "C"` function, a
constant, a static or a `#[repr(C)]` type of a public module of the crate root, or an item of the
extension interface (`crates/wz-capi-pico/src/ext_interface.rs`, `zext_interface_*`), the
versioned C interface through which the doors read what the core holds beyond the pico API: a
session's facts, a payload's bytes in place, and the core's in-callback mark. Of the other crates
of the stack a door names only stateless libraries (`wz-app-frame`, the models and pure values of
`wz-session-core`). No file of the core names a door, comments included.
A module the doors' library compiles for itself from the same file (`wz-capi-pico-ext/src/lib.rs`
says which) a door names freely, and that file is held to the doors' rules.
`scripts/wz-verify.sh layer_direction_gate` holds both directions over the sources (its rules 4 to 8
and `EXTENSION_DOORS`).

## 2. Two forms from one source

| Form | Libraries | How it is built |
|---|---|---|
| one library (the default) | `wz_capi_pico` | `wz-capi-pico` with the profile's features |
| two libraries | `wz_capi_pico`, `zext_pico` | the core: `wz-capi-pico` with the same features, compiled with `--cfg wz_additional_apart`; the doors: `wz-capi-pico-ext` with the features of that list it declares |

The additional library's names follow the core's. Its cdylib target is `zext_pico`, a neutral
word, the name it has when a build names none. Its imports from the core name the core
by the name its build is given, `WZ_CAPI_PICO_CORE_NAME` (`wz_capi_pico` when none is given):
on Windows each block of imports names the core's DLL itself (`raw-dylib`, written by
`wz_cdylib_build::pico_core_imports`), and elsewhere the build links the core of that name
(`WZ_CAPI_PICO_CORE_DIR`). A build that renames the core renames the additional library too:
on Windows `scripts/lib/pico_windows_package.py --library NAME --ext-library NAME` links it again
under its name, as the one library is, and on an ELF target `WZ_CAPI_PICO_EXT_NAME` gives it the
SONAME of the name it is copied to.

`wz_additional_apart` takes the door modules out of the core's crate root and nothing else: the
extension interface stays, since the other library calls it. It is a cfg given to the core's own
compile (given through the target's flags to the C library's build, `cargo build -p
wz-capi-pico-lib --config "target.'cfg(unix)'.rustflags = ['--cfg', 'wz_additional_apart']"`,
since `cargo rustc` would give it to the library's own crate alone) and not a cargo feature,
because it takes exports away, and a feature that removes what another crate of a build relies on
breaks feature unification. The core alone states the same capabilities as the one library and
answers the same conformance digest: the pair is the build the profile describes.

`wz-capi-pico-ext` writes no door. Its crate root compiles the door files of `wz-capi-pico/src`
again, by path, with the same cfgs, and gives them what they name:

- `crate::result`: the core's `result.rs`, constants only;
- `crate::ffi`: the core's `ffi/boundary.rs`, the panic guard and the thread-crossing pointer,
  which hold no state and which each library compiles for itself; with `call-cause`, the guard of an
  export and the calls a door makes of the core go through `zext_interface_call`, since the record
  of why a call failed is the core's (`crates/wz-capi-pico-ext/src/core_view.rs`, `told`; section 3, 5);
- `crate::door_reads` and `crate::e2e_verdict`: the runtime's rows and the program's time base
  held as a clock, each read through the extension interface, and a judge's verdict as C reads it
  with its writer, which hold no state either and which each library compiles for itself;
- every other `crate::<module>`: a module of `src/core_view.rs`, the core's C ABI as the doors
  name it, declared as a C program declares it from the headers and imported from the core library.

The features of the doors' library are the doors' own and the arm of the C types they read
(`unstable-api`, `local-queryable`, `query`, `event-ring`, `multi-thread`, `call-cause`), each the core's
feature of that name; both libraries are built from one list. On Windows the imports name the core's
DLL (`raw-dylib`); elsewhere `WZ_CAPI_PICO_CORE_DIR` names the directory of the core the doors'
library is linked to, which it then records as a library it needs.

`scripts/pico-additional-forms.sh` builds both forms on Linux; `scripts/lib/pico_windows_package.py
--form split` makes the Windows package of the second form, both DLLs with their import libraries
and symbols. Both libraries of the second form are built as the one library is, without `std`, by
the `capi-nostd` profile and its configuration (section 5). The one library is the form the profiles build (`docs/c-abi-engine-and-memory.md`
E7); the Platform lane builds the split package and holds it to the imports and the no-heap reading the one library is held to.

## 3. What crosses between the two

The boundary is an hourglass: a narrow C interface between two libraries that each keep their own
state, allocator and runtime.

1. **Handles are opaque.** A value of the core that a door holds (an owned string, a key
   expression view, a closure, a subscriber, a queryable, the copy of a loaned session or publisher
   a replay door keeps) is declared in `core_view.rs` as so many words of storage, the core's size,
   with no field the door could read; a type only pointed at is a type of no size. A door never
   holds a type of no size by value: in the doors' library the copy would hold nothing, and a
   pointer to it would point into the door's own memory, which the core reads as its value
   (`layer_direction_gate.py` rule 8). Fields are declared only where the C header declares them
   for a program to set (`z_get_options_t`) or read (`zext_session_facts_t`,
   `zext_declaration_event_t`, `z_id_t`). A door's own handles (`zext_owned_e2e_sender_t`, ...) are a
   word the core never reads.
   Where a door needs a word of the core's in such a value it asks for it: the queries that find every
   place of a replay cache's answers taken are a line whose links the core keeps in them
   (`ZEXT_AFTER_ANSWER_LINE`).
2. **What a library allocates, that library frees.** A door boxes its own state and frees it in its
   own `*_drop`. A refusal string a door writes is made by the core's `z_string_copy_from_substr`
   and dropped by the program with the core's `z_string_drop`. A payload a door puts is made by the
   core's `z_bytes_copy_from_buf` and moved into the core's put. Storage the program hands a door (a
   replay cache's rings, a subscriber's table of publishers) stays the program's and is never freed
   by either library.
3. **No object of a language runtime crosses.** No `FILE`, no heap block of one C runtime for the
   other to free, no Rust value: a door and the core exchange C scalars, pointers to `#[repr(C)]`
   storage and C function pointers. Each library defines its own allocator and panic handler, and
   links no `std` in a `capi-nostd` build.
4. **The interface's version is asked.** `zext_interface_version` answers the core's major and
   minor version. The doors call `zext_interface_major_3`, a function named by the major
   version, so the system's loader does not load the doors' library over a core of another major
   version, and a function added in a later minor version is an import the loader resolves by name
   too. At run time `zext_additional_interface` answers the version the doors were built against
   and whether the core answers one they run on.
5. **A call is counted once, by the core.** The record of why a thread's last call failed
   (`zext_call_get_cause`, with `call-cause`) is the core's. A door built apart has the core run its
   body as the program's call, and each core function it calls as a step of that call or aside from
   it (`zext_interface_call`), so a refusal inside a door is told as in the one library: of the
   door's call where the door answers its code, and of no call otherwise. A door that finds the
   storage a program gave it too short has the core note how many bytes it lacks
   (`zext_interface_short_storage`), so that is told alike too.
6. **A get a door asks ends with the door.** A replay subscriber asks its queries under a
   cancellation token the core makes for it (`zext_interface_cancellation_token_new`), none of those
   the program's pools state for itself, and cancels it as it goes, inside
   `zext_interface_run_in_callback`, so it waits for no callback of theirs. The body is the door's
   own, compiled into either library over the same C functions.
7. **The log is the core's.** A program gives the core alone a sink for its log
   (`zext_log_set_callback`, with `log-sink`), and a library built apart links a log of its own that
   nobody reads: what a door has to warn of it hands to the core (`zext_interface_warn`).

## 4. How the two forms are held to one behaviour

- **The view is the core's.** `crates/wz-capi-pico/src/additional_view_tests.rs` compiles
  `core_view.rs` into the core's tests and holds each declaration to the core's own: the size,
  alignment and field offsets of each type, the value of each constant, and the signature of each
  imported function, type for type. A declaration that drifts fails the core's build.
- **A door's calls are counted alike.** The same tests run the doors' boundary helpers
  (`wz-capi-pico-ext/src/core_view.rs`, `told`) over the core and hold them to the one rule the core's own are
  held to.
- **The doors keep to the interface.** `layer_direction_gate.py`, as above; a door that named a
  core item the view does not declare would not compile in the doors' library.
- **The wire is the same.** `crates/wz-integration-tests/tests/it/files/pico_additional_split_wire.rs`
  compiles one scenario (`crates/wz-capi-pico/tests/c/additional_split_scenario.c`: the interface
  version, why a refused call failed, an end-to-end sender and receiver, a replay cache served to
  a subscriber that comes later, a subscriber let go of while its query stands, a refusal string
  dropped across the boundary) against each form, runs it through a recording relay between its two
  sessions, and compares the network messages each side sent. The scenario's zenoh ids are fixed, so
  the sequence numbers derived from them are the same in every run, and an entity is named by how far
  its number lies from the first its session drew; the messages are compared as a multiset per side
  and channel, since which of two threads of a session sends first is the scheduler's in either form. Both forms are the
  `pico-forms` test fixture (`scripts/pico-additional-forms.sh`): the test asks for it wherever
  it runs, Layer Epico or by name, and a form that cannot be built is a failure.
- **A program sees one library.** The Windows package's test compiles every example and the check
  program against each form's package and runs them; the check program asks
  `zext_additional_interface` of the pair it links.

## 5. The additional library without `std`

`zext_pico` is built without `std`, as the core is, so the split form is held to the same no-heap
contract (`docs/upstream-parity.md`, D12) and the same imports as the one library, and no reading
is narrowed to the core (decided 2026-12-07).

### Why

Built with `std`, the library was refused by the package's no-heap reading
(`scripts/lib/pico_windows_package.py` `no_heap_reading`), which holds every library of a package
to imports its counter can stand in front of, on both widths: `zext_pico.dll imports
GetProcAddress of kernel32.dll`. The import table and the symbols of a split package of that
build (x64, the package of 2026-12-02) say where it came from:

- all ten calls of `GetProcAddress` and the one of `LoadLibraryA` lay in `std`'s backtrace
  printer (`std::backtrace_rs::dbghelp::Dbghelp::ensure_open` and `::symbol`, reached from
  `std::sys::backtrace`'s print), which the default panic hook links: it loads `dbghelp.dll` by
  name and finds each of its functions at run time;
- beside them the library imported Visual Studio's C runtime for `std`'s startup
  (`VCRUNTIME140.dll`, `api-ms-win-crt-runtime-l1-1-0.dll`), which the check of a library's
  imports (`library_findings`) refuses.

No door called either. Both left with `std`.

### What `std` gave the doors: nothing they name

The files the crate root compiles (the doors, `result.rs`, `ffi.rs`, `ffi/boundary.rs`, `sized*.rs`,
`option_defaults.rs`, `core_view.rs`) name no `std` path outside their tests: the doors are
written over `alloc`, `wz-host-sync` and the stateless libraries, as the core is. The crates of
the library's graph have no `std` feature on either. So `wz-capi-pico-ext` has no `std` feature,
and its crate root states what `wz-capi-pico-lib`'s does:

```rust
#![cfg_attr(panic = "abort", no_std)]
#[cfg(panic = "abort")]
wz_cdylib_runtime::c_library_runtime!();
```

Under a profile that unwinds (the workspace's own check, lint and test builds) the crate links
`std`, whose allocator and panic handler stand in, for the reason the core's library does: a stable
toolchain builds no unwinding artifact without it. Every build that is packaged or measured does
not unwind (`capi-nostd`, the one build a package holds).

### The runtime a library without `std` defines: one crate, `wz-cdylib-runtime`

What a Rust library without `std` must define in its last crate is a crate of its own, beside
`wz-msvc-runtime`, which is the same kind of floor. The additional library could not take it from
the core's crate: it reaches the core through C only, and a dependency on the ABI crate would link
a second core into it.

| In `wz-cdylib-runtime` | In `wz-capi-pico` |
|---|---|
| the global allocator's type over the host's heap (`CHeap` over `malloc` on a POSIX host, `ProcessHeap` over `HeapAlloc` on Windows) | the heap a program is handed (`z_malloc`, `z_realloc`, `z_free`: `os/unix.rs`, `os/windows.rs`) |
| `abort` and the panic's report (`panicked`, `PanicReport`, the write to standard error and to a debugger) | every other part of the host layer (clocks, locks, tasks, sockets) |
| the naming of the C library for a POSIX link (`#[link(name = "c")]`, `pthread`) | |
| the loading of `wz-msvc-runtime` on an MSVC target in a build that does not unwind | |
| `c_library_runtime!` (the allocator static, the panic handler, the personality routine and the local `_Unwind_Resume` of a POSIX host) | a macro of the same name that forwards to it, and is empty with no `os-host` or with `host-std` |
| the tests of the heap and of the report | |

The crate depends on `core`, `libc` on a POSIX host, `windows-sys` on Windows and
`wz-msvc-runtime` on an MSVC target, and on no crate of the stack. Its features are
`panic-report-formatted` (the report with its message; the core's feature of that name turns it
on) and `host-std` (a host build that links `std`: the C runtime is `std`'s, so
`wz-msvc-runtime` is not loaded beside it; the core's `host-std` turns it on). `wz-capi-pico`
depends on `wz-cdylib-runtime` under its feature `os-host` and keeps the path its last crates name:
`abi::c_library_runtime!()` in `wz-capi-pico-lib` and in any other library crate that builds it
names the core's macro, and neither names this crate. `wz-capi-pico-ext` depends on `wz-cdylib-runtime`
directly.

The one library's exports, C ABI and behaviour are those of the same code compiled from this
crate; the records that name the code's Rust path name `wz_cdylib_runtime::...`
(`deploy/inline_copies.json`, `deploy/size_ledger.json`,
the Platform workflow's heap step, the leg of the formatted report's tests in
`scripts/lib/nondefault_test_legs.toml`, the logic census).

### The link of the additional library

`wz-capi-pico-ext/build.rs` has what the core's library has for an MSVC target linked by the
toolchain's own linker (`wz_cdylib_build::emit_pico_ext_library` calls
`emit_link_without_sdk`): the import libraries of the system libraries a crate of its graph names
by `#[link]` (`getrandom` 0.2 is in this graph too, so the same two,
`PICO_NAMED_SYSTEM_LIBRARIES`) and `/NODEFAULTLIB`. The DLL's entry, the memory functions, the
stack probe and the frame handler are `wz-msvc-runtime`'s, linked into each DLL as labels neither
exports. The library builds where no Visual Studio is installed, as the core does.
`/NODEFAULTLIB` suits a library without `std` alone (`emit_link_without_sdk`), so a build with
that linker does not unwind; the package's two builds both abort.

On Linux `scripts/pico-additional-forms.sh` builds the doors' library with the profile, the
configuration and the flags it builds the core with.

### Allocator and panic between the two libraries

The hourglass is unchanged; what each side of it holds is stated without `std`.

- **Allocator.** Each library's last crate expands the macro, so each has its own
  `#[global_allocator]` static, of one type, over the host's one heap (the process heap on
  Windows, the C library's on a POSIX host). Rule 2 above stays the contract and is not relaxed
  because the heap is shared: a block is released by the library that took it, with the layout it
  was taken with, since a block past the heap's own alignment keeps the address the heap gave in
  the word before it and only its taker knows the layout. On Windows the additional library
  imports `GetProcessHeap`, `HeapAlloc`, `HeapReAlloc` and `HeapFree` and no other allocator,
  each a slot the no-heap program counts.
- **Panic.** Each library defines its own panic handler, as a Rust library without `std` must,
  and exports none. No panic crosses the boundary in either direction: both libraries abort where
  the panic is raised (`crate::ffi` is a plain call in both). A door's panic writes the report of
  the additional library's handler (the place, to standard error and on Windows to a debugger) and
  ends the process with the same fast-fail the core ends it with. The latch that keeps one report
  whole is each library's own, so two libraries that panic at once may each write a line before the
  first abort ends the process.
- **POSIX names.** Each shared object defines `rust_eh_personality` and `_Unwind_Resume` for itself
  and on Linux exports neither, so each library's tables and cleanup paths name its own, which
  abort, and nothing unwinds to reach them.
- **MSVC names.** Each DLL carries its own copy of `wz-msvc-runtime`: its own entry, its own
  security cookie. None is an export, so neither library sees the other's.

### Which reading counts the additional library after the open

On a POSIX host the no-heap program (`crates/wz-capi-pico/tests/c/pico_no_heap_after_open.c`)
defines `malloc` and its kin itself, which every shared object of the process binds to, so there
the count is the process's and the form does not enter. On Windows the count stands in the import
slots of DLLs, so which DLLs is stated here, in two halves that are held and a third that is not:

1. **What may be imported.** `zext_pico.dll` without `std` imports the process heap's four
   calls and no way to find a function by name, so the check of every library's imports
   (`allocator_import_findings`, and `library_findings`, which allows the additional library its
   package's core beside the system: `package_imports`) passes for it by the rule the core passes
   by, and is asked of both.
2. **What is counted.** The program redirects the slots of every DLL of the library it imports
   from, not of one: each DLL its own import table names for `z_open` or for a `zext_` function
   (`stand_in_front`), held to the same lists (an uncounted allocator, a resolver by name, an
   import by ordinal or delayed). It asks `zext_additional_interface` where the build's header
   declares it, before the open (`ask_additional`), which is its import from the library that
   holds the doors, so the additional library of the split form is loaded and its slots are
   redirected when the window opens. The package's test reads the program's own imports and fails
   a package one of whose libraries the program names nothing of (`unnamed_libraries`), so a
   library is never outside the count in silence. The count is one for the process: a family's row
   reads the allocations of both libraries as one number, the number the one library is held to,
   so the split form takes no row of its own.
3. **Not held: a door's own round.** No family runs a door after the open in either form (an
   end-to-end sender's protect, a receiver's judge), so what a door allocates in a round is read
   by no row, in the one library as in the split one. That is a family to add to the ratchet, one
   row for both forms, and until it is added D12 is read for the families the program runs and not
   for the doors.

### What else holds the two forms

- `pico-additional-forms.sh` and the wire comparison of the two forms compare what they compared:
  the exports of each form against the headers, and the messages on the wire.
- `layer_direction_gate.py`: the doors name no crate of the runtime; the crate root alone names
  it.
