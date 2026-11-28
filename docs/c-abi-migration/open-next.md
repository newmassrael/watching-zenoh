# Lane open-next: the open under zenoh-pico's

The lane follows `query-heap.md` 6.7 and 6.8 (lane open-path-1128), whose regions took the walk
of a plan off every preset open. The branch is `open-next-1128`, from int-1128m `cd4e64b41a`.
Nothing is built or run by this lane: the figures are main's run of
`scripts/pico-compare.sh opprofile open` on int-1128m `ba6ca3fc43` (`host-20261128T113536`,
the wz arm the size gate's `pico-client-coop-nostd` with `abi/peer` and
`abi/multicast-transport`, a region-only build), read from its `open-{P,W}-{20,120}.callgrind`
files and their `inclusive-{no,yes}` tables: an open is the 120-run less the 20-run over 100,
every fat-LTO node of one name summed, call arcs and call counts read with
`callgrind_annotate --tree=caller` and `--tree=calling` on the same pair.

## 1. The gap, by stage

P 50,432 against W 53,454 an open (1.06). W's open, exclusive, by what each function is:

| stage | an open | the largest bodies |
|---|---:|---|
| the tables lent at the open | 7,460 | `TableLender::lend_stride` 1,116, `Arena::cell_spans` 867, `Arena::lend_rows` 840, `lend_session` 769, `Registry::new` 752, `lend_seqs` 573, `RawRows::retain` 479, `TableLender::cell_spans` 357, `RowLender::next_raw` 186, `OwnSpans::carve_raw` 186, `lend_set` 165, `DirectFaces::lent_in` 147 |
| the link's life, interpreted by the SCE engine | 9,626 | `enter_states_from_rows` 1,347, `Turn::run` 1,173, `select_transition_from_rows` 1,053, `Turn::take_event` 997, `exit_active` 718, `EngineHost` 1,700 |
| the handshake's codec and the link's I/O | 9,373 | `UnicastRx::dispatch_datagram` 816, `StreamDriver::recv_with` 782, `read_declare` 519, the codec's readers and writers |
| the first declarations dispatched | 3,962 | `dispatch_event_but_samples` 500, the remote tables' `dispatch_iteration_event_with_local` 508 |
| the read task's turns within the open | 8,573 | `CoopEngine::link_wait` 1,332, `face_turn` 1,090, `open_links` 490, `next_due_ms` 465, `step_pump` 434, `drive_link` 427, `place_link_session` 388 |
| copies and fills | 3,829 | `memcpy` 3,226, `memset` 471, `memcmp` 107 |
| the configuration and the endpoint's text | 2,549 | `find_byte` 484, `from_utf8` 375 (251 of it the probe's `zp_config_insert`), `read_dial_host` 291 and its `Text::number` 110, `kept_text` 230 |
| the resolver and the dial | 1,653 | `getaddrinfo` 960 inclusive, `dial_step`, `begin_initiator` |
| the read task's thread | 2,048 | `pthread_create` 415, its stack and TLS, the cancellation points |
| the probe's close of each open | 1,418 | `close` 233, `end_links` 230, the tables' drops |
| the allocator | 903 | `malloc`, `free` and their bodies |
| the ABI's open | 1,109 | `assemble` 430, `z_open` 427 |
| the rest | 951 | the probe's and the thread's formatting |

zenoh-pico pays about 15,000 of its open in its allocator and about 4,000 formatting locators;
wz pays neither. Its lead is spent in the lends, the moves and the turns.

## 2. What the open does that the build already knows

**Every lend checked, and refused at length.** A region-only build opens every session in a region
laid out when it was compiled: its arena is reserved at the region's sum and every table is lent
the rows the region counted for it, so no lend of such an open is refused. Each lend still pays
the refusal's machinery. Per open, 36 tables are lent through `TableLender::lend_stride` (31 of
them by `lend_seqs`, the registry's and the dial face's set's lines) and 17 tables of buffers
through `TableLender::cell_spans`. `lend_stride` calls `Arena::lend_rows`, out of line, which
answers a `Result<(NonNull<u8>, u32), LendRefused>` through memory; `cell_spans` calls
`Arena::cell_spans`, which answers a `Result<CellSpans, LendRefused>` the same way. About 54 Ir
a table and 72 a table of buffers, for a bump of a cursor and one comparison with what is left.

**Each part built and then moved.** `memcpy` is W's largest body. By caller and call count, an
open: `assemble` 4 calls (416) and the move out of `lend_session`'s `Result` (257),
`engine_of` 1 (377), `Registry::new` 2 (262), `lend_session` 2 (250), its own `Result` (173)
and the copy of the region's plan into its frame (`lay_region_plan`'s `clone_from`, 87),
`place_link_session` 3 (208), `read_declare` 3 (195). The registry is built on the stack, lent
its rows there, and moved into `SessionLent`, into `Core`, and into the engine's place.

**The endpoint read three times.** The door's check and the engine's row each read the text with
`kept_text` (345 inclusive each, `find_byte` 460 of the two: two full scans of the text for
`#` and `?` a reading); the dial reads the row's text again with `read_dial_host` (401).
`2a18cdf0bb` holds why the door's check stays apart from the engine's reading (the door's codes
come before the open's own refusals); the scans and the dial's reading do not have that reason.

**The admission compares what no config can change.** `OpenRegions::admitted` compares the
config's `SessionLimits` with the set's (`memcmp` 107) where no config of the build states a
limit. Small; left for a later step.

## 3. Steps

| step | change | expected an open | bytes |
|---|---|---:|---|
| N1 | a lend is a bump: `Arena::take_rows` and `Arena::take_cells` lend the span with one comparison and answer `None` where they lend nothing, inlined where `TableLender` and `Arena` lend; why a lend was refused is worked out out of line, only when it was (`Arena::refusal`, `Arena::cells_refusal`), with the refusals of today's order and values | -1,000 to -1,400 (`lend_rows` gone from 36 lends, the two `Result`s through memory gone from 17 tables of buffers) | about neutral: the checks move, the refusal's making leaves the two hot bodies |
| N2 | the region's plan read where it lies: `lend_session` reads the admitted region's plan by reference, and copies no plan into its frame where the open is by a region | -100 to -150 (the 87 of the copy and the plan's making) | -20 to -60 |
| N3 | an endpoint's text scanned once for its cuts: `PicoEndpoint::read` finds the first `#` and the first `?` before it in one scan | -150 to -200 (one scan of the text less in each of the two readings) | about neutral |
| N4 | O3, the dial's reading made once: the engine reads each dial row's text into the dial's typed target as it writes the row, and the dial takes it | -150 to -250, and one reading less at each redial | a few bytes of each dial row |
| N5 | O6, each part built where it lies: the engine's place lent first, the registry and the core's parts written there, none built on the stack and moved | -1,500 to -1,900 | negative (no stack copies), the frames smaller |
| N6 | O1c whole: the region's lines placed at their offsets over the arena (`place_seqs`), as a client's region places them | -1,000 to -1,500 after N1 | about +250 B of offsets a shape, so only once the checked walk leaves the image |

The read task's turns within the open (8,573) shrink with `query-heap.md` 6.3's T2 and T3, and the
SCE engine's 9,626 with O4 (`sce-seam.md`). N1 to N3 take W to about 52,000 (1.03), N5 to about
50,300 (1.00), N6 with T2 and T3 to about 47,800 (0.95). Every step is judged by `opprofile open`
against `cd4e64b41a`, by `subprofile`'s receive (no step of a receive moves) and by the size
gate's preset cases.

## 4. Steps landed

| commit | step | what it did | what its tests hold |
|---|---|---|---|
