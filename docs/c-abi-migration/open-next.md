# Lane open-next: the open under zenoh-pico's

The lane follows `query-heap.md` 6.7 and 6.8 (lane open-path-1128), whose regions took the walk
of a plan off every preset open. The branch is `open-next-1128`, from int-1128m `cd4e64b41a`.
Nothing is built or run by this lane: the figures are main's run of
`scripts/pico-compare.sh opprofile open` on int-1128m `ba6ca3fc43` (`host-20261128T113536`,
the wz arm the size gate's `pico-client-coop-nostd` with `abi/peer` and
`abi/multicast-transport`, a region-only build), read from its `open-{P,W}-{20,120}.callgrind`
files and their `inclusive-{no,yes}` tables: an open is the 120-run less the 20-run over 100,
every fat-LTO node of one name summed, call arcs and call counts read with
`callgrind_annotate --tree=caller` and `--tree=calling` on the same pair. Main's run of the base
`cd4e64b41a` (`host-20261128T132214`), against which each step is measured, reads P 50,937
against W 54,654 (1.07): every stage below within 220 of this run but the read task's turns,
10,074 (+1,501), which follow the wall clock (W was late 99 times of 120 in that run).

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
| N7 | the session's last time given in its own state: a build without the advanced plane, its one other holder, keeps it in the handle's place the open lends, and takes no heap block for it at the open | -120 to -200 (one `malloc` at the open and one `free` at the probe's close, their wrappers and the count's atomics) | -80 to -200 on the preset cases (the block's making and refusal, its counted drop), the twin level (it has `advanced`) |

The read task's turns within the open (8,573) shrink with `query-heap.md` 6.3's T2 and T3, and the
SCE engine's 9,626 with O4 (`sce-seam.md`). From the base's 54,654, N1 to N3 take W to about
53,000 (1.04), N5 to about 51,300 (1.01), N6 with T2 and T3 (the turns' 10,074) to about 48,300
(0.95). Every step is judged by `opprofile open`
against `cd4e64b41a`, by `subprofile`'s receive (no step of a receive moves) and by the size
gate's preset cases.

## 4. Steps landed

| commit | step | what it did | what its tests hold |
|---|---|---|---|
| `eda133ddbb` | the design | sections 1 to 3: the open by stage, what it does that the build knows, steps N1 to N6 | none (a note) |
| `280a8f3603` | N1 | `Arena::take_rows` (inlined) lends rows with one test and answers `None` where `lend_rows` refuses; `TableLender::lend_stride` lends through it and no longer calls `lend_rows`; `Arena::refusal` (cold, out of line) makes the reason in the order `lend_rows` judged it (the ceiling, then what is left or the address space, then a 32-bit count). `Arena::cell_spans` answers `Option<CellSpans>` and `Arena::cells_refusal` (cold) the bytes asked and left, for `lend_byte_cells_of` and the lender alike | wz-session-core `bounded::tests::the_arena_and_a_lender_refuse_a_count_past_32_bits_alike` (64-bit hosts: rows of no bytes past `u32::MAX` refused as `OverCeiling { ceiling: u32::MAX }` by `Arena::lend` and by a lender, nothing taken, and `u32::MAX` rows lent; red if the bump takes a count past 32 bits or the refusal is judged in another order); `a_lender_refuses_a_table_of_buffers_as_its_arena_does` (red if the lender's refusal of buffers has other figures than the arena's, or a table of buffers is lent after the first refusal); the refusal tests before it (`a_lend_past_the_ceiling_or_the_arena_is_refused_and_takes_nothing`, `a_lender_counts_a_tables_bytes_off_the_stride_of_its_rows`, `a_lender_lends_no_kind_of_table_after_its_first_refusal`) unchanged |
| `db2975794d` | N2 | `lend_session` reads an admitted region's plan where the region keeps it (`ShapeRegion::plan`), and makes a plan in its frame only for an open laid out from its config (`runtime-plan`, tests); `lay_admitted_on` is gone, `lay_region_plan` and `ArenaPlan::take_on` are the tests' alone, `RegionPlan` is `pub(crate)` | wz-capi-coop `tests::arena::a_region_with_the_engines_places_holds_every_row_an_open_lays_out` now compares the plan an open reads (`region().plan()`) with the plan an open over the config lays out, in the region's form (`as_an_open_reads`; red if the region's plan differs from it); every open by a region (`an_open_by_a_set_of_regions_takes_the_region_of_its_shape` and the region-only legs) reserves and lends by that plan |
| `c847566da7` | N3 | `wz_session_core::locator_grammar::split_locator_and_config` (out of line) cuts an endpoint's text into its locator, up to the first `?` or `#`, and its config, all after the first `#`, scanning the text up to its first cut once for both separators and only the metadata after a `?` again for the `#`; `PicoEndpoint::read` takes both cuts from it where it cut the text at its first `#` and then scanned the head again for a `?` | wz-session-core `locator_grammar::tests::an_endpoint_is_cut_into_its_locator_and_config_as_two_cuts_read_it` (every order of the two separators, none, both at the start, a second `#`, a non-ASCII text: red if the locator is cut at a `?` past the first `#`, keeps a `?`, or the config is read from a later `#` or from the metadata); wz-capi-pico `endpoint::tests` (the kept texts of TCP, UDP and raweth endpoints) unchanged |
| `e4a27623b8` | N5, first part | `lend_session` writes `SessionLent` whole in a place of the open's frame (`&mut MaybeUninit<SessionLent>`) and answers `Result<(), ArenaRefused>`; `assemble` reads it there once (`assume_init`), so no `Result` of the lend is mapped into the open's error and moved out into its frame | no new branch: every open and every refused lend (`tests::arena`, the region-only legs, `tests::on_use`) runs through the one call site |
| `5af56285f1` | N1's bytes | `Arena::lend`, `Arena::vacant` and `Arena::lend_byte_cells_of` lend as a set of one table through a `TableLender` (`table`, `lend_stride`, `byte_cells_of`, then `finish`), so `Arena::lend_rows`, which carried a second inline copy of N1's bump, is gone and the bump is written once, in `lend_stride`; `Arena::cell_spans`, whose one caller is now `TableLender::cell_spans`, is written into it (`#[inline(always)]`) | wz-session-core `bounded::tests` and `placed::tests` unchanged in what they assert: every refusal of `Arena::lend`, `vacant` and the tables of buffers keeps its figures and its order, now judged by the lender's one body (`the_arena_and_a_lender_refuse_a_count_past_32_bits_alike`, `a_lender_refuses_a_table_of_buffers_as_its_arena_does`, `a_lend_past_the_ceiling_or_the_arena_is_refused_and_takes_nothing`) |
| `4a96700d03` | section 5's read | `PICO_CMP_SEPARATE_THREADS=1` runs the op role of `opprofile` under callgrind's `--separate-threads=yes`; the role's line is the sum of its threads' totals, and beside it `op_stages.py threads` gives, per thread slot, the Ir per operation, the read task's turns per operation (calls of `_zp_unicast_read_task_fn` on P, `*CoopEngine*>::face_turn` on W, `PICO_CMP_OPPROF_THREAD_TURN_<P\|W>` for others) and what the thread started in; then each thread's top functions, and an operation's stages for every thread as one and for each | `op_stages.py --selftest`: calls counted from `calls=`, three synthetic thread files read as 50, 25 (2.00 turns) and 3 Ir per operation, a slot only the larger run had counted from nothing, `--thread all` the sum, refusals of a run of one file, a missing thread and an arm not P or W; `pico-compare.sh selftest`: `opprofile_ir` sums thread files (42) and reads one file otherwise, `opprofile_calls` sums calls (3) |
| `65e49986de` | N5b, the lock in two steps | `init_lock_at` on the host's in-place and `std` mutexes (`wz-host-sync`), the kernel's (`wz-capi-port` `os.rs`) and `OneThreadLock`: the lock made where it stays and its value's place handed back; `os::mutex_place_in`; `LockForm::init_lock_at`, with `init_at` (the maker form, its check of the place written) provided over it | `a_mutex_made_in_two_steps_holds_what_was_written_at_its_place` in `in_place`, `std_lock` and `os` (red if the place handed back lies outside the mutex or the mutex is made held), `form::tests::each_forms_lock_made_in_two_steps_holds_what_was_written` (both forms), `one_thread_lock`'s `a_lock_made_in_place_holds_the_value_written_there` (now in two steps); the maker-form tests unchanged |
| `926cda2283` | N5b, the engine's state where it stays | `SharedClaim` is the place of a held value of the heap (`try_new`) or of counted memory (`placed`), written at `value` and held by `written`; its drop gives back the heap's memory or the count of the memory and drops no value (`Shared::placed_with` and `SharedClaim::made` are gone). After the open's last refusal `assemble` claims the engine's place, makes its lock (`CoreLock::init_lock_at`) and writes `Core`, its `TransportState` and its `SessionState` field by field from the locals they were made in, a pattern naming every field; `engine_of` takes the claim and the written state, guards the key arena by the lock (`CoreLock::guard_keys`), writes the engine's other fields and holds it | `kept::tests::a_placed_claim_let_go_of_before_its_value_is_written_gives_its_count_back` (new: red if a claim's drop frees a place it did not allocate, keeps the memory's count or drops a value), `a_value_made_from_its_place_lies_there` and the claim tests through `value` and `written`; every open (`tests::arena`, the region-only legs, `tests::on_use`) through the one path |
| `c132417ab0` | N5c, the registry where the lend keeps it | `Registry::init_at` (`wz_lent`) makes what precedes the registry (its lists' counts, the watches, the pools, the spares), writes each field at the place it is handed, a pattern naming every field, and lends its tables there (`lend_rows`); a refusal after the write lets go of it there (`ptr::drop_in_place`), so nothing is left at the place on `Err`. `RegistryRows` carries the plan's three counts (seven arguments, as `new` had). `lend_session` lends the runtime's place and the engine's before the registry, so the registry is the lend's last refusal, hands `init_at` the lend's own field, and writes every other field of `SessionLent` from its local, a pattern naming every field | `registry::tests` hold the registry through `Registry::new`, now the tests' by-value form over `init_at` (every lend, set and face of those tests through the one body); every open (`tests::arena`, the region-only legs, `tests::on_use`) lends through the field-by-field form |
| `0156a59b88` | N5c, the lend read where it lies | `assemble` holds the lend where `lend_session` wrote it (`LentHold`): read there, let go of there, whole, by any refusal after the lend (its `Drop`, `drop_in_place`), no `assume_init` copy. No part leaves it before the last refusal but the runtime's place, which has nothing to drop (`const` assertion on `RuntimePlace`). The udp ports leave `TransportTables` and come back apart (`PortsLent`, an out place of `lend_session`) and go to the links first, the open's last refusal; then the hold is given up (`LentHold::let_go`) and each part is read out once (`ptr::read`) as the value of its write into `Core` or `LentApart`, the reassembly handle no part keeps dropped where it lies, a pattern naming every field of the lend and of its transport's tables | `tests::arena::an_open_refused_at_its_ports_book_gives_its_arena_back_once` (new, `udp-listen`): links whose ports' book the heap refuses; the open answers `heap_refused(64)` and its memory is reserved once and given back once, every byte (red if the ports' line goes after `held.let_go()`, which leaves the lend held by nothing and its arena kept, or if the hold's drop or the runtime's is lost or doubled); `an_open_refused_after_its_lend_gives_its_arena_back_once` and `an_open_refused_at_its_drawn_zid_gives_its_arena_back_once` now hold the hold's drop of the whole lend (red if `LentHold`'s `drop_in_place` is removed or run twice) |
| `3a6b71f4dc` | N5b's red | the session's ids of its own gets (`local_requests`) are written as `LocalRequests::default()` under `local-queryable` and as `()` without it, as the state's other unit fields are, each under its feature (clippy's `unit_arg` stopped the build without the feature) | none of its own: every open writes the field through the one line of its build |
| `6be7e5d4f2` | the design of the opener's turns | section 7: the open's three turns read against the code, the three faults, H1 and H2, why T2 and T3 serve the open nothing | none (a note) |
| `dd160c5a76` | H1 | `open_links` makes the handshake's turns itself (`CoopEngine::open_turn`): a step of the dial role's pump (`pump_turn`, now handed the reading), then a look at the life (`next_input`, `drive_link`) only where the step established the link's session or ended its pump, or the life's time came, and the replay's first turn where the look brought the link up, at which the open returns; between turns the read's wait, handed back with the clock read under one take (`open_wait`). `link_is_up` is gone, `face_turn` is the reads' alone, and `LinkTurn::ended` is a `bool`: why the session ended is read by the open alone, which looks at the life itself | `tests::open_turn::an_open_brings_its_link_up_at_the_step_that_establishes_it` (new; each seed, every wait at rest spending its bound): the open returns with its link up, `face_turns` 0 (red if `open_links` turns its face through the read's turn), `open_looks` 1 (red if `open_turn` looks where no step moved the link), the world's clock where it stood (red if the open waits between the step that established its link and its look: the stand-in sends nothing past its OpenAck, so that wait spends the 10 s idle bound); every open of the other modules through the one path |
| `e0dc19db94` | H1's red | `LinkPhase` imported in `engine/direct.rs` only under `any(listen, group)`, where the face rows read it (taken from the client-l2 lane by cherry-pick, `f8e22aa75d`): a build without either warned of an unused import and failed under `-D warnings` | none of its own: every build without `listen` and `group` (the measured preset among them) compiles the import or not |
| `f8ffbc1ccc` | N7, the session's last time given in its own state | `SessionTime` holds `LastTimestamp` itself where the build has no advanced plane, the one holder beside the session; only a build with it shares the time through the counted heap block (`last_timestamp::shared::SharedLast`, `SessionTime::try_new`). `PicoSessionExt::new` makes it with `SessionTime::new` in such a build, so the open of the measured preset (no `advanced`, no `connectivity`) takes no heap block for the session's own state and has no refusal of memory after the engine's open (`drive.close()` and `Z_ERR_SYSTEM_OUT_OF_MEMORY` there go from `z_open` in that build) | wz-capi-pico `last_timestamp::tests::a_sessions_time_without_the_advanced_plane_takes_nothing_of_the_heap` (without `advanced`: made with every allocation refused, gives 4, 5, 9; red if `SessionTime::new` takes the block from the heap again) and `session_ext::heapless_tests::a_sessions_state_without_the_advanced_plane_is_made_with_the_heap_full` (without `advanced`, `clock-source`, `connectivity`, `admin-space`: `PicoSessionExt::new` is `Some` under a full heap; red if it calls `SessionTime::try_new` in that build); with `advanced` the clone and refusal tests unchanged |

N3 (one scan of an endpoint's text for its cuts) was not taken in the first round: about -150 an open for a
body of its own in the doors, where the preset cases must shrink; it goes with N4, whose reading
of the dial's target makes the same scan.

**Expected of N1 and N2, not measured.** Open Ir from 54,654 by about -1,100 to -1,550 (N1: the
36 lends through `lend_stride` lose `lend_rows`' call and its `Result` through memory, about 28
Ir each, and the 17 tables of buffers the refusal's making; N2: the plan's copy, 87, and its
making). `subprofile`'s receive does not move (no receive lends). The preset cases' bytes: N1
about neutral (the bump is written into `lend_stride` and `lend_rows`, the refusal's making
leaves both for one cold body); N2 -20 to -60 on the region-only cases (no vacant plan made and
copied in `lend_session`) and more on a `runtime-plan` case (no `take_on` in the open).

**Expected of N3 and the first part of N5, not measured.** N3: each reading of an endpoint (the
door's check and the engine's row, two an open) scans the text once where it scanned it for the
`#` and its head again for the `?`: one `find_byte` over a `tcp/` locator of about 18 bytes
less a reading, about -150 to -230 an open (`find_byte` was 460 for two readings of two scans
each). Bytes about neutral: the two cuts written into `PicoEndpoint::read` become one call, the new
body is the scan for two bytes and its slices, and `find_byte` stays for the pairs and the scheme.
The first part of N5: the move out of the lend's `Result` (257 in `assemble`) and the lend's own
(173), about -250 to -430, provided the one copy left, from the place of the frame into `lent`
(`assume_init`, a whole copy of a local no later code reads), is merged by the compiler's
stack-move of a dead local; if main's run still names a `memcpy` of `SessionLent`'s size under
`assemble`, that copy is the next part's to remove. Bytes slightly negative (no large `Result`
mapped into the open's error). From the base's 54,654, N1 to these: about 52,450 to 53,150.

**N4 read against the code: the open's premise does not hold.** The open dials once, so writing the
dial's typed target with the row moves the open's one reading of the text and removes none: the
-150 to -250 section 3 counted for N4 were N3's scans, now taken. What N4 still gives is a reading
less at each redial (a dial after a lost link, a turn out of Backoff), which no measured open
makes, and it costs: `DialTarget::Named` borrows its host from the text, so a row would keep an
owned form (offsets into its text); the reader is the stack's (`LinkPlan::new` picks
`read_dial_host` or `read_dial_address` by `SessionLinks::resolves`), which the body that writes
the rows (`open_source::write_text`, generic over nothing) does not know; and a text the reader
refuses must keep its refusal in the row until the dial, since the open binds its ports before it
dials (`open_links`) and a listen's refusal comes first. Not taken: it grows the preset cases for no
open. It goes with a measure of redials if one is made.

**N5, what is left.** `assemble` still builds `Core` in its frame from the parts (`memcpy` 4 calls,
416) and `engine_of` copies it into the lock's cell (`CoreLock::init_at`, `state.write(Confined(core))`,
377); `Registry::new` builds the registry in its frame (262), which `lend_session` then writes into
`SessionLent`. Each is built where it lies only where the place is handed to the code that makes
it: today the lock's cell is reached through a maker closure (`LockForm::init_at`,
`wz_capi_port::os::mutex_in`, `OneThreadLock::init_at`), and a closure that takes the parts holds
them moved into itself, as many copies as the frame's `Core`. The step, in order:

1. The lock made in two phases: each lock form makes its lock where it stays and hands back the
   value's cell (`NonNull<MaybeUninit<T>>`) for the caller to write: the host's mutex
   (`wz_host_sync::Mutex::init_at`), the kernel's (`kernel` in `wz-capi-port`), `OneThreadLock`.
2. The engine's place made first (`Shared::placed_with` and `SharedClaim::made` in
   `wz-runtime-coop`'s `kept.rs`, the count written and `NonNull<Self>` handed back before any
   field), every refusal of the open answered before it, and the engine's fields written in the
   open's straight line, `Core` as one struct expression written into the cell, so each part is
   copied once, from the local it was made in into its place.
3. `Registry::new` handed the place of `SessionLent`'s registry (N5c).

Expected after the three: -650 to -900 an open more (377, the frame's `Core`, the registry's 262),
the frames of `assemble` and `engine_of` smaller, bytes negative. Not taken this round: step 1
changes the lock of every host form (POSIX, Windows, the kernel's) in `wz-capi-port` and step 2 the
engine's place in `wz-runtime-coop` together, which this lane writes without a build; it is the
lane's next step, and its tests are the lock forms' (a lock made in two phases holds and lets go
as one made with a maker) and every open's.

**N1's bytes, read again.** Main's run of N1 and N2 against `cd4e64b41a` read the open at 53,407
(-1,247) and the client case and the API twin +124 and +126 B. Read against the code, not measured: N1
wrote `take_rows` (`#[inline(always)]`) into both bodies that lend rows, `Arena::lend_rows`, which
`Arena::lend` and `Arena::vacant` still called out of line, and `TableLender::lend_stride`, so the
bump was written twice, and it added two cold bodies with their calls (`Arena::refusal`,
`Arena::cells_refusal`); N2 takes the plan's making and its copy out of `lend_session`, so it is not
the growth. `5af56285f1` lends every table of an arena through the lender's one body, removing
`lend_rows` and `Arena::cell_spans`' own body. Expected: the preset cases at or below the base, the
open about N1 and N2's 53,407 (the 36 lends were inline in `lend_stride` already).

**N5b, landed; expected, not measured.** `engine_of`'s copy of `Core` into the lock's cell (`memcpy`
377) is gone, and with it the frame's `Core`: `assemble`'s copies of the large parts (416, four
calls) now land in the cell, so -350 to -450 an open; bytes negative (one copy less, no closure's
environment, `engine_of` and `assemble` with smaller frames). The registry is still built in
`Registry::new`'s frame (262) and copied through `lend_session`'s (250) and `SessionLent`.

**N5c, landed; expected, not measured.** The registry is written once, at the lend's place, by
`Registry::init_at` (`c132417ab0`), and the lend is never copied whole (`0156a59b88`): the copies
of `Registry::new`'s frame and its `Result` (262), of `lend_session`'s `SessionLent` (250) and
`assemble`'s `assume_init` of the whole lend go; each part is copied once, from the lend's place
into the engine's. Expected: -400 to -750 an open; bytes negative on the `wz_lent` cases (no
`Result<Registry, _>`, no `SessionLent` temporary and its copy, one drop of the lend on every
refusal path where the compiler kept a drop flag for each partly moved field), about neutral on
the region cases (the field-by-field writes and the hold only). `subprofile`'s receive does not
move. What stays: the registry is copied once more, from the lend into `Core`. Built where it
stays, it would lie in the arena as the region form's does (`RegionField`): a row of the plan and
of every region, the engine's place smaller by as much, every preset sum moved; not taken here.

How each refusal lets the lend go, in the open's order:

| refusal | where | what the lend holds | how it goes |
|---|---|---|---|
| the arena, the tables' lender, the round, the steps, the plane, the runtime's and the engine's places | `lend_session` | nothing at its place | `lend_session`'s locals, as the compiler drops them |
| the registry's lists, watches, pools, spares | `Registry::init_at`, before its write | nothing at its place | as above |
| the registry's tables, its sets' marks, its unpeered set, its lent sets | `Registry::init_at`, after its write | the registry alone | `ptr::drop_in_place` of the registry where it lies, then `lend_session`'s locals (the plane, the round, the arena) after it |
| the endpoints' texts, the entropy's cell, the zid, the rooms' place, the faces' read slots, the watchers' plane, the admission, the wait room | `assemble` | the whole lend | what the open made since, in reverse, then the hold: `drop_in_place` of the lend, its fields in their order, the arena last |
| the runtime's tables | `assemble` | the lend, its runtime's place read out (nothing to drop) | as above |
| the ports' book (`udp-listen`) | `assemble` | the lend; the ports apart, let go of by the links' refusal | as above |

After `held.let_go()` nothing refuses: every part is read out once, or let go of where it lies.

**The lines this lane holds in `crates/wz-capi-coop/src/engine.rs`**, for the order of merges with
client-transport-1128, which is to change `assemble`'s cold error plumbing: `LentHold` and
`PortsLent` (after `SessionLent`); `lend_session`'s signature and its body from the transport's
lend to its end (the ports apart, the places before the registry, `Registry::init_at`, the
field writes and their pattern); in `assemble`, the lend's call and its hold, the runtime's read
(`.runtime(clock.clone(), ...)`), the ports' line moved before `held.let_go()` and everything
after it that reads the lend (the links' tables and cells, the rooms' places, every
`ptr::read(&lent...)` in the state's writes, `LentApart`'s reads, the reassembly's drop and
`_every_part_is_taken`). The refusals' own `map_err` lines before the hold is given up and
the helpers `heap_refused`, `lend_refused` and `lend_exhausted` are not changed: a change of the
error plumbing that keeps those calls where they are merges beside this; a refusal moved after
`held.let_go()` breaks the hold's one rule.

**N6 read against the code: its premise holds, its size does not.** The zenoh-pico preset opens
by regions and links no walk: `config-policy` is the one feature of `wz-capi-pico` that names
`wz-capi-coop?/runtime-plan` (off in the preset), and `wz-capi-coop`'s `listen` and `group` no
longer name it. The trade, by section 3's figure: the lines' offsets a shape, about +250 B, over
the preset's four shapes (the dial role, a `tcp/` listener with and without a dial, a group;
`udp-listen` is off in the preset), about +1 KB of data, against what N1 left of the 31 lends by
`lend_seqs`: a bump, a comparison and a call each, about 20 to 28 Ir, so -650 to -870 an open.
Under the size target (the preset cases shrink) N6 in that form is not taken. It pays only where
the offsets are not stored a shape; the first read is whether the four shapes' registry lines
differ by more than the counts of the faces' sets (`Registry::new`, `lend_set`), so that one
table of strides with the shape's counts multiplied in at the open places them.

## 5. The read task's turns within the open

10,074 an open in the base's run, 8,573 in the run section 1 reads (+1,501 with W late 99 of 120:
the opens ran back to back, and how much one wait of the read task gathers follows the clock).
`open_links` (490) is the opening thread's own wait for the handshake; the read task starts once
`open_links` returns, and each of its turns is a whole read (`read_faces::<true>`: the read slot
tried, `wait_on_faces`, `face_turn`'s look and its pump's step, the session's bookkeeping): one with
nothing come yet, one or more for the declarations the router sends after the open, and one at the
close that stops it. zenoh-pico's read task in the same window blocks in its link's receive and
decodes what came; it gathers no wait set and runs no look.

Two ways the stage comes down, in this order:

1. **The read first** (main's, before any change): the stage split by thread (`callgrind`'s
   `--separate-threads=yes` on the open's pair) and the read task's
   turns counted an open, so the turns are named and not inferred from the clock. A turn whose wait
   found nothing and whose look found nothing due is the turn pico's task does not make.
2. **T2 and T3** (`query-heap.md` 6.3), which make every such turn cheaper: T2, the pass's owed
   question (the ledger's due and counts, the jobs' next due, the ports to ask, a retraction owed)
   held as atomics by their writers under `&mut Core` and read with no lock; T3, the pump's due kept
   between its services and read again only where its step armed or moved a timer, where
   `TransportTimers::next_due_ms` (465 an open) polls the handshake's tracker and reads
   `ReadUnder::of`'s three words at every turn, `wz-session-core`'s `transport_timers.rs`.
   Expected: 150 to 250 and about 150 a turn; over the open's turns, -800 to -1,500.

Neither is taken by this lane this round: both are the turn-structure lane's steps (T2 and T3 not
begun there), and T3 changes `wz-session-core`'s drive, which every engine steps.

The read of step 1 is `PICO_CMP_SEPARATE_THREADS=1 scripts/pico-compare.sh opprofile open`
(`4a96700d03`): the open's line by thread slot, and the read task's turns an open as the calls of
its turn function in its own thread. T2 and T3 are designed against that reading.

**The per-thread reading, and what it changes.** Main's run of `PICO_CMP_SEPARATE_THREADS=1
scripts/pico-compare.sh opprofile open` at `4a96700d03` over the base with N1's bytes: P's
opening thread 48,770 an open, its read task's thread 1,189 and no turn of it within the open; W's
opening thread 50,854 an open with 3.13 calls of `face_turn` an open, its read task's thread 2,066
with 0.32. The turns this section counted are the opening thread's own: `open_links` waits for the
handshake by turning the faces itself (`face_turn`, the pump's step, the look), and the read task
starts too late to make more than one in three opens. W's opening thread, by its largest bodies:
`memcpy` 3,104, `Turn::run` 1,042, `TableLender::lend_stride` 1,008, `cell_spans` 578,
`enter_states_from_rows` 565, `strtoul` 485, `RawRows::retain` 475, `Turn::take_event` 474,
`memset` 454. So T2 and T3 are designed against the opener's turns in `open_links`, about three an
open: by the per-turn figures above, -900 to -1,250 an open; the read task's 0.32 a turn gives them
little. That is the lane's next step.

## 6. The request to SCE (O4): the link's machines turned without rows

For main to forward to an SCE session; it restates `sce-seam.md` section 10 against this run, and
names the machines, the transitions and the Ir.

**Which machines.** Two documents of wz run on every open, each `sce:kind="statechart"`, neither with
a `<parallel>` or a `<history>`:

- `sources/session/session_fsm_unicast.scxml` (`wz_session_core::drive::SessionEngine`), the
  transport's handshake: `Init` to `LinkOpening` (`outbound.start`), to `Opening`, entered at
  `SentInitSyn` (`link.opened`, `send_init_syn` on entry), to `GotInitAck` (`init_ack.received`,
  `send_open_syn` on entry), to `Established` (`open_ack.received`); at the probe's close,
  `Established` to `Closing` (`session.close`) and `Closing` to `Closed` (`link.lost` or
  `closing.timeout`).
- `sources/session/unicast_link.scxml` (`wz_session_core::link_life::UnicastLink`), the link's life:
  `Idle` to `Dialing` (`link.open`), a dial made (`dial.made`) and `Dialing` to `Handshaking`
  (`handshake.begun`), `Handshaking` to `Up` (`handshake.done`), and at the close `Up` to
  `Closed` (`link.close`).

About a dozen transitions an open, each a turn of SCE's Rust runtime that reads the document's rows:
`select_transition_from_rows`, `exit_states_from_rows`, `enter_states_from_rows` and `exit_active`
(`backends/rust/runtime/src/helpers/microstep.rs`), `entry_path` (`helpers/tables.rs`), the event
queued and taken again (`Turn::take_event`, `engine.rs`, and the host's queue and store).

**What SCE must change.** For a document of this class (SCE ADR 0148, "a machine whose document
leaves Appendix D's main loop one step per event takes a reactive turn"), the generator prints the
turn as code: a `match` over the active leaf and the event whose arm runs the source chain's exit
actions, the transition's content and the target chain's entry actions, all fixed when generated
(no parallel or history makes them depend on the configuration), and stores the target leaf; an
event an action raises in the turn is taken in the same call, not queued through the host. No row,
exit set or entry path is read at a turn. Chosen per document where it is the smaller form, with
an exhaustive differential test against the table form (every state and event of both documents,
the actions' order and the stored leaf compared).

**Expected.** Of the stage's 9,626 an open, the bodies that walk rows and queue events
(`enter_states_from_rows` 1,347, `Turn::run` 1,173, `select_transition_from_rows` 1,053,
`Turn::take_event` 997, `exit_active` 718, `EngineHost` 1,700: 6,988, with `exit_states_from_rows`
and `entry_path` about 880 more) leave; the arms' own work, the host's duties and a `match` a
turn stay: about 1,800 to 2,800 an open, so -6,800 to -7,800, W from the landed steps' 52,450 to
53,150 to about 44,700 to 46,350 (P 50,937). Measured by `scripts/pico-compare.sh opprofile open`
(those rows gone from the open), the size gate's sessions area not above its reading before, and
the `link_life` and `dial_in_flight` tests unchanged. Nothing in wz changes until SCE lands the
form and a pin move brings it (`sce-seam.md` section 5).

## 7. The opener's turns: the handshake as the open's own turn

Section 5's per-thread read puts the open's turns on the opener's thread: 3.13 calls of
`face_turn` an open, where P's opener makes none. Read against the code (`engine/direct.rs`),
each is the read's whole turn of a face, which `open_links` makes until `link_is_up`:

| turn | the wait (`wait_on_faces`: `link_wait`, `Core::idle_wait`) | the look (`life_turn`) | the step (`pump_turn`) |
|---|---|---|---|
| 1 | none: the pump the first drive placed is due at once (`pump_due_us` 0, noted by `place_link_session`), a look of no time | nothing moved: the clock, `next_input`, `Ledger::owes`, the jobs' due, the quiet judgement, `LinkTurn` filled | the pump's first service, and the InitAck where it has come: the OpenSyn sent |
| 2 | for the OpenAck | nothing moved, as above | the OpenAck read: the link's session established |
| 3 | for whatever the peer sends next | `Established` read, `HandshakeDone`, the face brought up, the bookkeeping the moved face table owes, the replay's first turn | what followed the handshake (the router's first declarations) read and dispatched |

The first turn waits for nothing in any build: the InitSyn left as the pump was made (the role's
activation in `LinkSession::init_in`, where the build defers none to the first step), and at
callgrind's pace the InitAck has come by the first step, so the turns are three; 0.13 an open it
has not, and a turn for the InitAck comes between. Each pass of the loop takes the session's
lock once more for `link_is_up`.

Three faults of structure, each the read's turn run where the open owes none of it:

1. **The look comes before the step.** The OpenAck is read by turn 2's step, after its look, so
   the link is brought up by the next look, after a wait for whatever the peer sends next
   (`step_pump`: "a link the step establishes is brought up by the next look"). Against a peer
   that sends nothing after its OpenAck the open waits the session's idle bound (`idle_wait_ms`)
   before it returns. The textbook order is the step, then the look its event owes.
2. **The look asks what nothing owes.** The open is the session's one reader and holder until it
   returns: no handle of the session is out (the read task is started on the engine the open
   returns, `SessionDrive::start_read_task`), so no get, job, declaration, publish or close can
   be owed; a port's connection and a group's input wait for the first read, as no turn of the
   open serves them today either. The ledger's question, the gets' sweep, the jobs' due, the
   quiet judgement and the `LinkTurn` they fill are a read's.
3. **The wait gathers what the open does not serve.** `Core::idle_wait` gathers every face,
   port and group and the session's wake under the session's lock into the session's buffer,
   which the look hands back under the lock again.

**H1, the open's own turn** (`CoopEngine::open_turn`). A step of the dial role's pump
(`pump_turn`), then a look at the life only where the step moved the link (its session
established, its pump ended) or the life's own time came (`DirectSlot::life_due_us`), each read
off the slot and the face's end with nothing of the session held. The look is `next_input` and
`drive_link` under one take of the lock, as a read's look carries the life; a look that brought
the link up tells the replay's first turn (`turn_replay` through `live_on_link`) and the open
returns. The turn steps first: a pump just placed is due at once (`pump_due_us` 0), so its first
service is made before any wait, as a build whose activation waits for that service
(`session-slot`) needs. The wait after a turn that left the link down is still the read's
(`wait_on_faces`), handed back with the clock read under one take (`open_wait`). The open makes
no `face_turn` and no `link_is_up`; `LinkTurn::ended` becomes whether the look ended the
session, the why being the open's alone (`drive_link`'s `Err`, which only the open reads).
What leaves the open: turn 3's wait and its look, the general part of every look, the takes of
the lock for `link_is_up`. What followed the handshake is read by the first read, as zenoh-pico's
read task reads it, and the bookkeeping the bring-up owes is run by that read's look
(`Ledger::owes` finds the face table moved), as the tests that count the bookkeeping already
allow ("whatever the open left owed is served by the reads right after it").

After H1 the open waits once, for the OpenAck, where the InitAck came by the first step, and
twice where it did not.

**H2, the open's own wait.** The link's input, or its room where it owes a write, until the
slot's due (`DirectSlot::due_us`: the life's wake and the pump's due), with no take of the
session's lock and no buffer of the session's: the link's facts are its site's (`SiteFacts`:
input held, write owed), its wait is the one its record holds, read once at its making
(`place_link_session`), and the wait is one entry on the stack handed to the stack's waits
(`LinkWaits::wait`), as the quiet read waits on its kept set. To settle before it is written: the
clock and the epoch a step reads lie in the session's state (`Core::clock`,
`Core::session_time`), and a clock the program moves ends a wait by the session's wake
(`wake_beside`), so the wait needs the clock's reading outside the lock, or one take for the
clock alone. **Not taken**: after H1 the open waits once (twice 0.13 an open), so H2 would take
about 450 an open (the gathering and the hand-back's take) for a wait body of its own beside the
read's, which every read keeps: bytes up on every preset case, which the size target refuses. It
pays where the open waits more (a dial answered later, a peer slow to answer), which the preset's
measured open does not.

**T2 and T3 for the open.** Neither serves the open after H1. The open asks no owed question
(T2). Every step of a handshake moves its state, whose deadline the tracker arms anew
(`TransportTimers::next_due_ms`), so the pump's due is read after each such step whatever T3
keeps; T3 serves an established link's steps, which a read makes.

**Expected of H1, not measured.** W's opener reads 50,854 an open with 3.13 face turns
(section 5), the turns' stage 8,573 (section 1), about 2,500 a turn past `drive_link` and
`place_link_session`. H1 takes from the opener's thread two of the three waits (turn 1's look of
no time and turn 3's wait: `link_wait`, the stack's wait and the hand-back's take, about 700
each), the general part of three looks (about 250 each), `link_is_up` (about 60 each) and turn
3's step (about 250): -2,300 to -2,900 of the turns. Beside it, turn 3's step's records and its
look's bookkeeping leave the opener's thread: the first declarations dispatched (3,962 in
section 1) and the bookkeeping (about 500) are made by the first read, on the read task's
thread, which makes them within the probe's window only where it runs before the probe's close
(0.32 turns an open now). W's line, its threads summed: -2,300 to -2,900 where the read task
reads them in the window, up to -7,000 where it does not; W from 52,139 (N5b's measure) to about
49,300 to 49,800 in the first case. The subprofile's receive: a read's look no longer returns the
`Option<OpenError>` (its `LocatorText` of `MAX_LOCATOR_LEN` bytes) in its `LinkTurn`; level or
lower. Bytes: `open_turn` and `open_wait` are new bodies, `link_is_up` and the open's call of
`face_turn` go, and `LinkTurn` shrinks in `life_turn`; about level on the preset cases.
