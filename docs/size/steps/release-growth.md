# Release growth: what the delivered library gained since 0.2.0, and what takes it back

Replacement `release-growth`. A structural replacement in the sense of the size register: judged when
it is complete, each step's move written in its row. This note is the measured table, the targets, the
bodies each part deletes, and what the parts do not reach.

## 1. Measured

The delivered form of the pico C ABI library (x86-64, thin wrapper of one pinning repository over
`wz-capi-pico`, profile `capi-nostd`), stripped. MT is the threaded build, ST the single-threaded one.
Base is 0.2.0 (92d19565c3); head is b02cb8c61ec. The wrapper's own layer changed by a few KB between
the two and is not separated. The group step that builds a node's machine (4e40ccfa60c) is in neither
head nor this note's branch; one tip of it read +38,828 B on the Windows verdict image, and a
later partial reading (the 120 largest moves, total not read) +16,883 B, so the gap grows when it lands
([group-by-the-links-bodies.md](group-by-the-links-bodies.md) section 7.4).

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
the rest is the same features grown. An earlier reading of the Windows verdict image laid almost all of
such growth to the bodies of defect fixes; that was not read again here.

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

"Everything else" was not split further: a body inlined into a caller was not attributed to its own
source.

The Windows x64 DLL was read the same way apart (functions in `.text`, 0.2.0 against b02cb8c61ec,
+177,367 in all):

| family | growth | the bodies named |
|---|---:|---|
| open config and open table | +37,627 | `open_table/*` about 35,000, `zext_open_table_from_config` 10,186 |
| group | +31,830 | |
| sending and waiting for room | +24,831 | `pump_wait` +10,570 and `sleep_on_what_is_named` +3,810 against `seat_wait` -8,198 and `lead_read` -6,038; `push/put.rs` +4,477 |
| tokens and declarations | +16,531 | |
| links | +15,901 | `posted/rooms.rs` +10,062, Windows alone: `Port::sleep_for` 7,034, `wait_beside` 1,561 |
| history | +15,447 | |
| queries | +8,613 | |
| codec | +2,423 | |
| other | +24,164 | `engine.rs` +9,098, `engine/direct.rs` +7,080 |

## 3. Targets

Each image of section 1 at or under its 0.2.0 value, with no more instructions, no deeper stack and
no more RAM than 0.2.0. Two routes are closed by measurement and are not proposed again: the ABI crate
built for size (instructions of the seven operations +4 to +11 per cent) and cold marks (no byte).
Merging copies of one generic instance is worth 2,678 B at most.

## 4. The bodies to replace

A later note, [size-030-structural.md](size-030-structural.md), reads the delivered form again by
body, names seven replacements with their rows and corrects the figures below where it says so.

**A later reading** of the x64 Windows text at 893ee4e977f8 against 92d19565c30 puts the growth at
+129,984 B (1,705,846 to 1,835,830): group +25,132, sending +24,224, the step +23,803, queries
+14,021, unattributed +8,735, declarations +8,294, receiving +6,667, key ids +6,084, and the channels
fell 8,200 (a family there is not one of section 2's). It also names large bodies that do work done
elsewhere in the library, whether or not they grew: deleting one offsets growth anywhere.

**Order.**

1. **The group (R4).** The one replacement with zenoh-pico read by line, a design, a target and a
   body that stays: another lane holds its files and its code. Its target is the per-job table of
   [group-by-the-links-bodies.md](group-by-the-links-bodies.md) section 7: 134,391 B at 0.2.0 against
   180,555 B now (Linux MT). That is a target and not a forecast; whether the design reaches it is
   not settled there.
2. **The open table (R1).** Ruled: not done by switching the feature off; it lands only together with
   a separate host library that carries the tool, which is the transfer lane's work. zenoh-pico has
   no twin, wz's own DLL form names neither capability, and only `open-table-tool` brings
   `open-table` in. The delivered figure is of a pinning repository's form, which names both. Leaving
   the maker of tables out of that form takes its bytes (`zext_open_table_from_config` 10,186 on
   Windows; 17,395 of Linux MT symbols as a sum, not a measured saving).
3. **The waits for room (R2)**, with `posted/rooms.rs`, Windows alone.

**None of the larger bodies the later reading names is ready to be taken first**: none has both a
body that stays and a target in bytes yet. Read again by source file on the Linux MT symbols of
section 1:

| candidate | its upper bound | what was read | what is still needed |
|---|---:|---|---|
| the read's own loops over `row_step`, which stays (10,981) | 47k | the loops now: `run_task` 10,223, the owner thread's body 12,280, `own_pass` 7,138, `lead_read` 6,476, `seat_wait` 319 = 36,436 (48,566 at 0.2.0). `lead_read`, `own_pass` and `owner_turn` wait differently (a leader among threads, an owner of rows) and step through `row_step` already; `run_task` is a dispatch to three tasks | which of the waits is a second body and which is a policy; zenoh-pico's read and lease tasks read beside them |
| replay and "told" walks as one walk of what a link is owed | 72k | files named for replay hold 116,418 B, the feature itself among them; bodies named `tell` or `told` 77,737 (68,584) | the walks listed one by one, and which existing body would be the one kept |
| a separate DTLS port | 31k | its own three files hold 20,223 B (21,473); copies of generic bodies over the port type are not separable by file | the symbols of a build without the port |
| readers of locator text | 23k | grammar, group, dial and endpoint files hold 19,247 B, and one grammar already serves the engines | a second reader of one text, if there is one |
| the repeated-push cache | 23k | not read | nothing: taking it out costs speed, which the target forbids |
| listen code in programs that never listen | 42k an image | a static link's matter: the shared library exports every call | not for this artifact |

R3 has no place in the order: every get of the subscriber already leaves by one body (`ask`), as
zenoh-pico's by `_ze_advanced_subscriber_run_query`
(`vendor/zenoh-pico/src/api/advanced_subscriber.c`), and what differs among the `ask_*` bodies is
what each decides. Its estimate of up to 3,000 below was read from names and sizes alone.

R4 has a design: [group-by-the-links-bodies.md](group-by-the-links-bodies.md), with zenoh-pico read
by line, and its section 7 for what the group grew since. For R1 to R3 zenoh-pico's bodies have not
been read line by line beside these, which the structural procedure asks first. Net figures compare the bodies of each part with the
bodies that did their work at 0.2.0, so a renamed body is not read as growth.

| part | head | 0.2.0 | net | new form and estimate |
|---|---:|---:|---:|---|
| R1 the open table (68 bodies; the largest: `zext_open_table_from_config` 10,169, `zext_open_table_to_text` 2,915, `state_config` 2,445, `state_row` 2,009) | 43,285 | 4,689 | +38,596 | unknown: the settings already have one list that the write, the read and the text walk, so a further fold has to be read in the source |
| R2 the waits for room (`pump_wait`, `passes_until_room`, `sleep_on_what_is_named`, `legs_until_room`, `room_within`, what is left of `seat_wait` and `EachPass`) | 23,613 | 21,344 | +2,269 | unknown: mostly bodies that moved; `lead_read` beside them fell by 5,971 |
| R3 the history's asks (`ask_history`, `ask_recovery`, `ask_again` and the asks beside them) | 17,524 | 15,131 | +2,393 | one table of asks and one body that sends and times one; up to 3,000 off |
| R4 the group's step, beats and sockets (`read_one`, `step_group`, `groups_again`, `own_sends`, `settle_groups`, `lay_link_told` for `bind_link_told`, and the bodies beside them) | 43,776 | 30,775 | +13,001 | the design's remaining steps (2 to 5) delete 55,428 B of MT symbols; whether that reaches 0.2.0 before the node machine is not settled, and with it is not likely |

The rest of the group family's +38,906 is in bodies outside R4.
**No set of bodies found so far closes the gap** (228,288 B on Linux MT, 198,144 B on Windows). With the
five switches off, 198,144 - 73,216 = 124,928 B remain on Windows; R1 goes with the switches and is not
counted again.

## 5. Not a replacement of code, and decided elsewhere

- Linux: the delivered form is built with `capi-nostd.toml` alone. It loads `.eh_frame` and
  `.eh_frame_hdr` of 311,216 B (MT) and 285,416 B (ST), which `capi-discard-unwind-tables.toml`
  (part of the release form of `capi_library_build.py`, docs/c-abi-size-diet.md T7) moves to the
  debug file. By subtraction, not by a link, MT reads about 2,721,000 and ST about 2,466,600, both
  under 0.2.0. It takes the tables out and leaves the code's growth as it is. The cost is the one T7
  states: a stack walk through the library needs the debug file.
- Windows keeps its tables: the system's exception handling reads them. No such lever exists there.

## 6. What each step is judged on

A step states its move on the delivered form (Linux MT and ST, Windows x64 DLL), which the size
verdict's four images do not build: three of them hold no open table. Instructions are read by the
operation counts and stack by the stack gate, per step.
