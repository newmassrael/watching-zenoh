# Release growth: what the delivered library gained since 0.2.0, and what takes it back

Replacement `release-growth`. A structural replacement in the sense of the size register: judged when
it is complete, each step's move written in its row. This note is the measured table, the targets, the
bodies each part deletes, and what the parts do not reach.

## 1. Measured

The delivered form of the pico C ABI library (x86-64, thin wrapper of one pinning repository over
`wz-capi-pico`, profile `capi-nostd`), stripped. MT is the threaded build, ST the single-threaded one.
Base is 0.2.0 (92d19565c3); head is b02cb8c61ec. The wrapper's own layer changed by a few KB between
the two and is not separated.

| image | 0.2.0 | head | growth |
|---|---:|---:|---:|
| Linux MT, file | 2,804,136 | 3,032,424 | +228,288 |
| Linux ST, file | 2,561,880 | 2,752,032 | +190,152 |
| Windows x64 DLL, file | 2,700,800 | 2,898,944 | +198,144 |
| Windows x64, .text | 2,428,561 | 2,610,673 | +182,112 |

Linux sections that moved (MT, ST): .text +180,896 / +146,976; .eh_frame +30,184 / +26,992;
.eh_frame_hdr +4,800 / +4,368; .rodata +5,600 / +5,824; .data.rel.ro +3,520 / +3,136;
.rela.dyn +2,592 / +2,016; .bss -512 / -512.

Five switches that 0.2.0 did not have are on in the head (read at 1a9209fc63bd): with all five off the
same comparison reads MT +139,096 and ST +102,560, so the switches are MT 82,952 and ST 79,656 and
the rest is the same features grown, almost all of it the bodies of defect fixes.

## 2. The same features, by family (.text, symbol sizes; five switches off against 0.2.0)

A body is given to one family by its name and source file, so a family's edge can move a few KB to
its neighbour. A body inlined into a caller counts in the caller.

| family | MT | ST | the five switches, MT |
|---|---:|---:|---:|
| group and multicast | +38,906 | +31,655 | +3,793 |
| history, replay and cache | +12,768 | +13,395 | +1,192 |
| sending and waiting for room | +12,377 | +9,398 | +3,889 |
| links and runtime | +10,909 | +7,805 | +1,694 |
| queries and replies | +10,132 | +9,854 | +477 |
| codec | +5,704 | +5,840 | +120 |
| tokens and declarations | +5,261 | +1,069 | +3,772 |
| open configuration text | -2,699 | -2,938 | -3,427 |
| the open table (a switch) | 0 | 0 | +40,077 |
| everything else | +17,723 | +2,493 | +9,525 |

## 3. Targets

Each image of section 1 at or under its 0.2.0 value, with no more instructions, no deeper stack and
no more RAM than 0.2.0. Two routes are closed by measurement and are not proposed again: the ABI crate
built for size (instructions of the seven operations +4 to +11 per cent) and cold marks (no byte).
Merging copies of one generic instance is worth 2,678 B at most.

## 4. The bodies to replace

Estimates are read from names and sizes, not from an attempt; none is a measurement.

| part | bodies it deletes | new form | estimate, bytes off |
|---|---|---|---:|
| R1 the open table's per-field code (68 bodies, 43,285 B) | `state_config`, `state_row`, `state_path`, `state_group`, `state_link`, `state_device`, `PolicyStatements::state_row`, `StatementsOf::state_path`, `tell_row` | one static descriptor of the settings, read by one walk that writes, reads and prints | 10,000 to 20,000 |
| R2 the waits for room (`pump_wait` 10,599, `passes_until_room` 4,673, `sleep_on_what_is_named` 3,760, `legs_until_room` 2,072, `room_within` 1,248) | the per-caller loops of these five | one wait over one list of named rooms | 3,000 to 6,000 |
| R3 the history's asks (17 bodies, 17,524 B; 15,131 B at 0.2.0) | `ask_history`, `ask_recovery`, `ask_again` and the asks beside them | one table of asks and one body that sends and times one | up to 3,000 |
| R4 the group step (the generated machine and its reads) | none in wz: the bytes are the generator's | a smaller emission, asked of the generator | not estimated |

R1 to R3 together are at most about 29,000 B. The Linux gap is 228,288 B and the Windows gap
198,144 B. **Replacing bodies does not reach the target.** With the five switches off on top (about
73,000 B on Windows) the remainder is still about 90,000 B.

## 5. Not a replacement of code, and decided elsewhere

- Linux: the delivered form is built with `capi-nostd.toml` alone. It loads `.eh_frame` and
  `.eh_frame_hdr` of 311,216 B (MT) and 285,416 B (ST), which `capi-discard-unwind-tables.toml`
  (part of the release form of `capi_library_build.py`, docs/c-abi-size-diet.md T7) moves to the
  debug file. By subtraction, not by a link, MT reads about 2,721,000 and ST about 2,466,600, both
  under 0.2.0. The cost is the one T7 states: a stack walk through the library needs the debug file.
- Windows keeps its tables: the system's exception handling reads them. No such lever exists there.

## 6. What each step is judged on

A step states its move on the delivered form (Linux MT and ST, Windows x64 DLL), which the size
verdict's four images do not build: three of them hold no open table. Instructions are read by the
operation counts and stack by the stack gate, per step.
