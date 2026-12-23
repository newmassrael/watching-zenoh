# The open in stages: each stage's values alone on the stack (replacement ST-7)

Status: design, 2026-12-22, lane `stack-paths-1221`. Replacement ST-7
(`deploy/size-steps/register/ST-7.toml`). Kind: a structural replacement, judged at its
completion (section 6). Figures are marked **M** where they are a reading of a measured run or a
library's machine code, **R** where read from the source at origin/main `6bbdaf8370`, and **E**
where estimated.

## 0. The cell

The session's deepest stack is its open. In the multi-threaded form with `tls/` and a time base,
session 1 of the deterministic run peaks at 8,968 B (core `bbacf34f5e`, the run's stack sites)
**M** against the compared library's 6,624 B in the same run **M**. The steps ST-4c and ST-4d
moved it by 16 B either way: each took one value out of one frame, and the chain stayed the
same five frames held at once. This replacement changes the chain's shape.

## 1. How it was read

- wz: the stack sites of the deterministic run (`sim/detsim_guard.c`, symbolised from the
  library's debug information), session 1's peak, frame by frame, with the slots of
  `place_session` and `assemble_at` read from the same library's DWARF variables **M**.
- zenoh-pico: its library built at the pinned source (the twin's control library), each function's
  prologue read as `stack_frame_gate.prologue_frames` reads one (pushes, `sub` of `rsp`, return
  address), and the deepest chain of direct calls from `z_open` **M**; what each frame holds read
  from `vendor/zenoh-pico` **R**.

## 2. zenoh-pico's open, line by line

zenoh-pico's session is taken of the heap first (`_z_session_rc_init`), and every stage after
writes into it through a pointer; each stage holds only its own few locals, and the config is
read by key where it lies (`_z_config_get`), never copied.

| frame | B | what it holds | source |
|---|---:|---|---|
| `z_open` | 128 | the options copied (`z_open_options_t opts`), the zid (16 B), the result | `src/api/api.c` @ `z_result_t z_open(` |
| `_z_session_init` > executor init | 128 + 64 + 32 | the session's fields written through `zn` | `src/session/utils.c` @ `z_result_t _z_session_init(` |
| `_z_executor_null` | 4,104 | the executor returned by value: its task table | the deepest of pico's open, a sibling of the link chain |
| `_z_open` | 208 | the two locator lists (`_z_string_svec_t`, 24 B each), the mode | `src/net/session.c` @ `z_result_t _z_open(` |
| `_z_open_locators` > `_z_open_locators_client` | 112 + 160 | the pending peers list | `src/net/session.c` |
| `_z_open_connect_locator` (`_z_open_inner` inlined) | 160 | the clock, the retry state, one locator by pointer | `src/net/session.c` @ `static z_result_t _z_open_connect_locator(` |
| `_z_new_transport` | 272 | the link and the establish parameters of one locator | `src/transport/manager.c` @ `z_result_t _z_new_transport(` |
| `_z_open_link` > endpoint parse | 176 + 48 + 96 + 80 + 176 + 216 | one endpoint (`_z_endpoint_t ep`) and its config map, read when the link is made | `src/link/link.c` @ `z_result_t _z_open_link(` |
| `_z_unicast_open_client` > `_z_unicast_handshake_open` | 8 + 880 | the two transport messages of the handshake (`ism`, `iam`) | `src/transport/unicast/transport.c` |
| `_z_link_recv_t_msg` > decode | 336 + 416 | the receive buffer view and the decode of one message | `src/transport/common/rx.c` |

Chains: the executor's init 4,456 B (`z_open` 128, `_z_session_init` 128, 64, 32, 4,104); the
link's open and handshake 2,680 B (`z_open` 128, `_z_open` 208, 112, 160, 160, 272, 8, 880,
752). An endpoint's text is read once, where its link is made, 792 B below `_z_open_link`'s
caller; the session's creation reads none.

## 3. wz's open, as the run reads it

| frame | B | what it holds | source |
|---|---:|---|---|
| `place_session` (`assemble_timed` inlined) | 3,744 | the statements copied at entry (632), the input built as `assemble_at`'s argument (800), the reading's `Result<OpenReading, _>` (624), the policy and the `SessionTls` read more than once (76 and 152 B slots), the `tls/` channel's place (224) | `crates/wz-capi-pico/src/session.rs`, `place_session` |
| `Session::assemble_at` (`lend_session` inlined) | 2,416 | the config moved through the frame (672, copied in from the input and out into the image), the plan laid out (448), the lend's `Result<Lent, _>` (320), the open's places (128), the transport tables (120) | `crates/wz-capi-coop/src/engine.rs`, `assemble_at`; `engine/open/region.rs` |
| `OpenEndpoints::admit` > `walk` | 96 + 160 | the walk over both roles' lists | `crates/wz-capi-coop/src/open_source.rs` |
| the admission's closure (`admit_text`, `row_text` inlined) | 816 | a made text (`LocatorText`) and the link settings' judgement of the endpoint's config | `open_source.rs` @ `fn admit_text(` |
| `locator_text::endpoint_extent` | 1,056 | the endpoint's view and a whole `LinkConfigRead`: a value of every key of the link's table and their read rows, of which the extent keeps two numbers (`taken`, `malformed`) | `crates/wz-runtime-coop/src/locator_text.rs` @ `pub fn endpoint_extent(` |
| `locator_grammar::read_link_config` | 672 | the same reading being built | `crates/wz-session-core/src/locator_grammar.rs` |
| sum | 8,968 | | **M** |

The texts are judged inside the lend (`engine/open/region.rs` @ `texts.admit(`), so the
judgement's chain stands on the two largest frames of the open; and every text is read twice,
by the judgement and again by the write into its row (`write_into`, `row_text`), each time
through the whole reading.

## 4. The structure

Two forms, both the textbook's:

1. **Stages called one after another.** The open is a sequence of stages, each a call from a
   shallow caller that returns before the next, so only one stage's slots are on the stack at a
   time: the endpoints judged before the session's image is taken, then the image taken and
   assembled, then the links. A stage that needs what an earlier one found is handed its answer,
   a few words, never the earlier stage's frame.
2. **Large values written at their place.** What the session keeps (its config, its statements,
   its links' channel) is written where the session's image keeps it, by the stage that makes it,
   and read there afterwards; no frame between holds a copy.

And the reading of an endpoint's text is one pass over its span that keeps what its caller asks:
the judgement and the row's extent ask two numbers, so the walk keeps two numbers; a link that
reads its statements asks their values, so that walk keeps them, where the link is made.

## 5. The steps

| step | change | deletes | s1 after (MT twin) |
|---|---|---|---:|
| ST-7a | the extent of an endpoint read by a walk of its span that keeps the bytes taken and whether it is malformed (`config_extent`), for the judgement and the row's text; the values of the keys read only where a link reads its statements | `endpoint_extent`'s whole `LinkConfigRead`, and `metadata_malformed`'s, on the judging and writing paths; the same of each pair `without_material` judges, of a group's metadata (`read_metadata`) and of `EndpointView::metadata_unread` | 9,000 **M** (on main's 10,072) |
| ST-7b | the endpoints' texts judged as a stage of their own where the open's input is built, before the assembly's frame (`OpenEndpoints::judge`, out of line, kept in `OpenInput.judged`: `OpenInput::of` and the pico ABI's `place_session`), against the batch the config states; what it keeps is the first refused text alone, its role, row and a reason code, a few bytes (`JudgedTexts`), and the lend builds only the refusal it answers, out of line (`OpenEndpoints::admit`), in the order it answered before, so no refusal moves; and each group's endpoint read into its row where the row lies, so `GroupRows::over` holds no group plan by value | the reading of every text under `assemble_at` in the lend's admission (`region.rs`, `on_use.rs` @ `texts.admit(`), the chain of 1,728 B (`admit` 96, `walk` 160, the judging closure 816, `read_link_config` 656) on top of `assemble_at`; `GroupRows::over`'s 1,700 B, read below | 6,900 **E**; the first form measured 9,508 **M** (refusal bodies by value in `place_session` +848 and `assemble_at` +816, the peak moved to `assemble_at` and `GroupRows::over` 1,700); the second form 7,640 **M** (130d0bd730d on f1fd4603227: `place_session` 3,872, `assemble_at` 2,448, the group read's frame 1,712 to 1,104 in `JoinsToRead::read_into`; MT `.text` -768, `.rodata` -128; s2 11,720), 740 B over its estimate, made up in ST-7d |
| ST-7c | the open's statements read where the config holds them and its input lent to the assembly, the config written once from where the ABI built it into the image (main's ST-4c and ST-4d, folded here) | the 632 B copy of the statements, the input's 800 B argument slot, `assemble_at`'s 672 B config slot and its two copies | first part (the folded ST-4c's steps, taken ahead of ST-7b): 7,880 **M**, `place_session` 3,728, `assemble_at` 2,416; the rest 6,300 **E** |
| ST-7d | the open's values written where they are kept, none built in a frame and moved, a step for each, judged by d9's reading of the frames at each tip (DWARF scopes and the code); s1 is the largest of four branches: off `assemble_at`, the endpoint texts' write, the plan's laying out and the telling of the tables' rows as the assembly ends (`engine_of`), and the making of a link's session (`place_link_session`), so all four are cut; a step on a branch that is not the peak moves s1 only once the others are under it | the slots below | 5,600 **E**, at or under 6,624 |
| ST-7d1 | the open's blank plan made in the plan's own place (`ArenaPlan::blank_in`, out of line), so `from_config` holds no plan of its own | `from_config`'s 448 B `ArenaPlan` made at its frame and copied into `assemble_at`'s `laid_out` | 7,352 **M** (cf266c99258: `from_config` 624 to 304; the peak moved to the texts' branch: `place_session` 3,872, `assemble_at` 2,448, `walk` 64, `write_into`'s closure 336, `EndpointTexts::write` 624; the plan's branch second at 7,320) |
| ST-7d2 | each endpoint's text written in its row's own place (`EndpointTexts` writing through `push_in_place`, `row_text_into` making its text in the row, the one body that makes a row's text), so neither the write nor its caller holds a text of a row's bytes | `EndpointTexts::write`'s row made at its frame and moved into the table, and `write_text`'s `made`, each a `LocatorText` of `MAX_LOCATOR_LEN` bytes; `row_text`, a second body making a row's text | 7,336 **M** (18cf09001c5 on cf266c99258: the write's 624 and its closure's 336 gone, three frames of 48 in their place; the texts' branch cut as aimed, and the peak moved to the link's branch, below, which stood at 7,336 since ST-7d1; the plan's branch third at 7,320; MT `.text` +80, `.eh_frame` +64) |
| ST-7d3 | a refusal of the plan's laying out written into the plan where it is met (first form: `ArenaPlan::refuse` inlined; kept out of line since, three slots of 32 B being left in the walk's frame and `.text` +172), and the entity rows judged once on the open's path: `lay_out` judges them and hands their refusal to the walk (`lay_out_judged`), which keeps it where it kept it, and the open, whose `abi_rows` judged them first, hands none | `lay_out`'s eight 32 B `ArenaRefused` slots, each a copy handed to the out-of-line `refuse` on its `Err` branch alone (`pool_rows`, `peer_rows`, `reassembly_pool`, `receive_buffers`, `key_bytes`, `held_replies`, `held_queries`, `entity_rows`; the `tried!` sites hold none and are left as they are); `lay_out`'s second `entity_rows` on the open's path and its 176 B frame under the walk's (a region's and a count's plan judge the rows once, in `lay_out`, ahead of the walk) | the plan's branch -224 to -400 **E**; measured -128 **M** (9522f63bf77: `lay_out` 512 to `lay_out_judged` 384; `.text` +172, `refuse` inlined at its sites; d9's reading: three `ArenaRefused` slots left, so `refuse` is out of line again) |
| ST-7d4 | the pico ABI's `place_session` reads its policy and its TLS where they are kept | `SessionPolicy`'s slots of 76 B and `SessionTls`'s two of 152 B; the 448 B union of the scouting locator's result | both branches, measured at the step |
| ST-7d5 | `assemble_at`'s lent places written where the engine keeps them | `OpenPlaces` 128 B and `TransportTables` 120 B in `assemble_at`'s frame (the lend's `Result<Lent>` is one value cut by SROA into 120 B of slots, no copies: not a target) | both branches, measured at the step |
| ST-7d6 | `assemble_at` and `place_session` as stages called in turn (the config read, the pools and the scout, then the assembly), so their frames are never on the stack whole together; the host links' part of the plan held by the plan itself | the slots of both held across all their branches; the host links' second form of the plan (`wz-zenoh` `HostPlan`, `links.rs`, and its `take`), which `OpenPlan` holds as one part of its own, moved as one field | at or under 6,624 |
| ST-7d7 | the link's branch: a link's endpoint config read where its caller keeps it (`read_link_config_in`, out of line; `read_link_config` a thin wrapper making the place) | `read_link_config`'s own 472 B `LinkConfigRead`, made in its frame and copied to `LinkSettings::with_endpoint_config`'s (the two frames 608 + 656) | the link's branch -472 **E**; -464 **M** (68ec7c124ea, about 6,872); the wrapper inlined at eight callers first grew MT `.text` +2,528, both bodies out of line since 9522f63bf77 (`.text` -2,384 on it); s1 7,264 **M** there, its peak the telling of the rows (ST-7d10) |
| ST-7d8 | the link's session parameters made once and moved by value down to the link's actions (`place_wire`, `build_wire`, `place_actions`, `init_core`), apart from `WireMaking`, the endpoint's statements and the session's offer written over its fields, not built again by struct update | the 1,088 B `SessionInitParams` made in `link_params` (direct.rs `place_link_session`), again under `link-settings` and `handshake-offer` (`build_wire`), and the copy `WireMaking` (1,176 B) carries into `place_wire` | the link's branch about -1,088 **E**; the first form (f7cae5b993d) lent the parameters by reference and cloned them for the actions: `place_link_session` 3,808 to 3,280, but `place_actions` 1,600 on the chain (the clone, `.text` +1,060), s1 7,352 **M**; moved by value since |
| ST-7d9 | a link's records written in the row's own place (`RowRecords::Link`): `wire_parts` handed the place rather than returning them through `WireBuilt` and `PlacedWire` | `FaceRecords` 1,672 B in three slots of `place_link_session`, and the most of `WireBuilt` (1,872 B) that carries them | the link's branch about -1,600 **E**; with ST-7d7 and ST-7d8, `place_link_session` about 1,100 and the branch about 4,200 **E** |
| ST-7d10 | the session's tables tell their rows to the engine's lists once the assembly has returned, in the caller's frame (`assemble_at` an inlined caller of the old body, `assemble_unpublished`), so the lock that telling takes and what its release publishes never stand on the assembly's frame | `engine_of`'s telling of the rows (`publish_rows`), and the release's chain on top of `assemble_at` (16 + `let_go_moved` 128 + `publish_verdicts_at` 304 + `transport_under` 64) | that branch about 4,384 **E**; measured with ST-7d8's first form at 6623b19b176: the chain gone (`engine_of` 432 to 400, `publish_rows` 64 apart), the plan's branch about 7,256, s1 7,352 on the link's branch |
| ST-7d11 | each limit the plan's walk lends rows by judged in the plan's own out-of-line body (`ArenaPlan::lent`, by `lent_asked` of the limit's `*_limit`), which writes a refusal into the plan's one place for it (`refused`, the first kept), so the walk holds no judgement's answer of its own; `peer_rows` gone, its one judgement the reply payload's limit | `lay_out_judged`'s slots of the answers of `reassembly_pool`, `receive_buffers`, `key_bytes`, `held_replies`, `peer_rows` and `held_queries`, each a `Result` of 40 B holding a 32 B refusal (d9: seven slots of 32 B at e7a43007076, `pool_rows`' and the entity rows' left) | the plan's branch about -160 **E**, `lay_out_judged` about 240; measured (aa9b6caa731): `lay_out_judged` 400 to 192, the plan's branch about 7,016, MT `.text` -272, s1 7,176 **M** (-48), its peak moved to the rows the links are lent (ST-7d12) |
| ST-7d12 | each row the program's transport is lent written where it lies, field by field (`Row::write_over`, and `Link::write_over` out of line, by `write_fields!`, a module of the session core's own since), the rows of a lent run and of the heap alike (`Rows::lend` and `Rows::push_with` hand each row's place to its writer), so neither the lend nor the heap's push holds a link of its own | `SessionLinks::lend_program_queues`' 752 B under `assemble_unpublished` (the peak at aa9b6caa731: `assemble_unpublished` 2,448, `lend_program_queues` 752, `Link::over` 32, `new_machine` 8), its lend inlined down to `Rows::lend`, which held the link `Link::over` returned before moving it into its row (its locator alone 255 B); `Link::over` and `Link::with_storage`, the two bodies that made a link by value | the rows' branch about -550 **E**; s1 then the plan's branch, about 7,016 **E**; measured (401462115c3): `lend_program_queues` 752 to 192, s1 7,176 to 7,016 **M** (-160), MT `.text` -80, the peak back on the plan's branch (`place_session` 3,936, `assemble_unpublished` 2,448), taken over by ST-8 (`open-in-place.md`) |

The link's branch, read by d9 at 18cf09001c5 (7,336 B): `row_turn` 992, `Session::look` 480, `begin_handshake` 784, `place_link_session` 3,808, `LinkSettings::with_endpoint_config` 608, `read_link_config` 656, `walk_pairs` 8. `place_link_session` has the whole making of a link's session inlined (`place_wire`, `build_wire`, `wire_parts`, `place_link`): `WireBuilt` 1,872 B, `FaceRecords` 1,672 B in three slots, `WireMaking` 1,176 B, `SessionInitParams` 1,088 B in four pieces, `LinkSettings` 176 B. The parameters are made three times (`link_params`, then twice by struct update in `build_wire`) and with the records moved by value from `wire_parts` to the row; the slots overlap, so they are not all whole at once, but the frame is near their sum. It is the same principle as `place_session`'s (ST-7d4): a value written where it is kept rather than made in a frame and moved; the two frames are cut by separate steps, being separate code. Splitting `build_wire` out of line is left until ST-7d8 and ST-7d9 are measured, since it moves the peak to the larger half rather than removing a value.

`assemble_at`'s 2,448 B, read by d9 at 9522f63bf77, the frame under the plan's branch once ST-7d10 moved the telling of the rows off it: `laid_out` (`MaybeUninit<ArenaPlan>`) 448, the lend's `Result<Lent>` 320 in pieces, `OpenPlaces` 128, `Result<KindRows>` 128, `TransportTables` 120, `dial_life` 112 and `Result<TableRows>` 112 in one slot, `Result<Option<NodeClockBound>>` 96. `engine_of` 432 holds `EngineParts` 216 with the node clock's bound inlined (88). Read again by d9 at aa9b6caa731: the input (`OpenInput`, 816) and its config (`CoopConfig`, 672) are no slots of the frame, the config going from the caller's place to the engine's in one copy; the named slots are about 1,256 B, and the rest, about 1,100 B, unnamed temporaries (85 `movups`), taken for the lend's and the kinds' rows' pieces on their way to the engine. The next cuts are the plan's place and the lend's pieces written where the engine keeps them; each a step of its own, measured.

`GroupRows::over`'s frame, read off its body (d9 measures 1,700 B in the MT twin): `read_joins` reads each group's endpoint (`GroupPlan::read` over `parse_group_locator`) into a `ReadJoin`, a `GroupJoin<Result<GroupPlan, Refusal>>` of some 400 B (`UdpGroup`: the endpoint's 96-byte text, its address, and `GROUP_JOIN_CAPACITY` = 11 extra addresses of 17 B each; the plan's `LinkSettings`), and the item is moved by value through the map's closure, `with_endpoint`, the loop's item and `GroupSlot::init_in`'s argument before it is written into the row: four copies of one plan in the one frame, all inlined into `over`. The step reads each plan into the row's own `join` field, out of line, so the frame holds a pointer and the join's flags. Measured, the frame went from 1,712 to 1,104 B, not to a few words: the four copies were not what it held. What is left are the locals of `LinkStatements::of_node`'s statement and of `parse_group_locator`'s result, each a value of `read_into`'s own frame; the step left them there, under the plan's laying out, since the peak no longer runs through them.

Each step's completion proof, the table filled at its tip:

| step | tests that hold it | measured by | lands when |
|---|---|---|---|
| ST-7a | the reading of every endpoint form the open's tests name gives the same extent and refusal as before (`open_source` tests, `locator_text` tests), plus a test of a span cut at a malformed pair | the run's stack sites: `endpoint_extent` and its reading | tests green; the step's own frames smaller |
| ST-7b | a text past its role's rows and one its reader refuses are refused before any memory is taken (`redial_heap`'s refusal tests, `open_source` admission tests); the rows hold what they held | the stack sites: the admission's chain off `assemble_at` | tests green |
| ST-7c | the session's config and statements read in the image equal what the ABI stated (`open` tests of each ABI, pico `open`, `time_base`) | `place_session` and `assemble_at` frames | tests green |
| ST-7d1..9 | the open's refusals at each branch give back what was taken (`region`, `on_use` tests); a plan laid out at the open equals the one the build lays out when it is compiled (`arena` tests of `planned` against `count`); a link's reading of its endpoint is the span's alone wherever it is written (`locator_grammar` tests) | `assemble_at`'s, `from_config`'s and `lay_out`'s frames, `place_session`'s, `place_link_session`'s and the link's reading of its config | tests green; each step's slots gone from d9's reading |

## 6. Completion

Targets, by case: in the multi-threaded form of the cell (`tls/`, a time base), session 1's
peak at or under 6,624 B; in `pico-peer-coop` and `pico-api-coop-nostd`, the open's frames
read at each step's build, none larger than before, and the deepest of them at or under
zenoh-pico's link chain, 2,680 B, plus the frames of what the ABI writes that pico does not.
Judged at ST-7d's tip: s1 at or under the target, no reading of an endpoint that keeps the key
values off a link's own statements, no judgement inside the lend, no copy of the statements or of
the config in a frame, RAM not grown in any image.

The wz bodies the replacement deletes: `endpoint_extent`'s and `metadata_malformed`'s whole
reading (`LinkConfigRead` built to keep two numbers); the admission's call in the lend, both
`region.rs` and `on_use.rs`; the second reading of each text in `write_into`; the copy of
`Stated::OPENING` at the open's entry; `OpenInput` handed by value and `assemble_at`'s config slot
with its copy in and copy out; `assemble_at`'s one frame of every branch.
