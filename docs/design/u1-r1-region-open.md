# R1: the region open admits `listen` and `group` (lane U1)

Status: design, 2026-11-30, on K1c (`bd34abe598`, on K1b `6538d56277`). Step R1 of the one session
core (`u1-one-session-core.md` sections 3.6 and 5.2, estimate -10,000 to -14,000 B on the twin).
The design of sections 1 to 4 was read at that commit with nothing built, every fact cited as file @
item. What was built and measured since is recorded where it was read ("Part 1 as built", 5.1); the
state of every part on main is section 3.1.

## 1. Readings

| fact | where it is today |
|---|---|
| `listen`, `group` and `runtime-plan` choose the lent policy, `tables-on-use` on-use, the rest the region | `crates/wz-capi-coop/build.rs` @ `fn table_policy()` |
| the region keeps one face's set | `engine/registry.rs` @ `pub(in crate::engine) const FACE_SETS: usize = 1;`, `registry/placed.rs` @ `struct RegistryRows` (`sets`, `set_rows`) |
| every region set is written at the open, its non-zero empty parts over the zeroed head | `registry/placed.rs` @ `fn write_parts` (`rowless_over_zero` for each of `FACE_SETS`) |
| the region's dial role's set is a fixed place, not built by a source | `registry/placed.rs` @ `fn dial_set`, `engine.rs` @ `set.write(FaceSet::placed(dial_set))` |
| a face that comes is built its set where its record lies, by a source the region form lacks | `engine/faces_added.rs` @ `session.registry.make_set(held.at(), set)`; `engine/registry.rs` @ `fn make_set` is `cfg(any(wz_lent, wz_on_use))` |
| the lent source lends a place's span at the place's first face, so a place no face took is never written | `registry/sets.rs` @ `fn reserved`, `fn build` |
| the owed tokens' line names no rows: the walk lends them from the arena | `registry/owed.rs` @ `const fn place` (`of_room::<FaceTokens, SESSION_MAX_REMOTE_DECLS>(at, 0)`) |
| the peers' pools are lent from the arena at the open | `engine/registry.rs` @ `PeerPools::lent(arena, keys, rows.peers.pools)` in `init_at`; `wz-session-core/src/peer_tables.rs` @ `SHARES_ROWS` |
| the read slots' rows are laid out in the arena whatever the policy, but only for a session that takes faces | `arena.rs` @ `const fn lay_direct_faces` (`cfg(all(not(wz_round), not(wz_on_use)))`, `TAKES_FACES`) |
| a region's plan is laid out once for a shape; the ABI's region is a dial-only shape | `arena.rs` @ `pub struct ShapeRegion`, `const fn dial_only`, `const fn listening` |
| the region and the arena are one reservation; a zeroed memory leaves unwritten pages unresident | `arena.rs` @ `fn reserve_after`, `fn reserves_zeroed`; `arena.rs` @ `struct HostPages` |
| the code that assumes a region session has no face but its dial role's | 43 sites of `not(any(wz_lent, wz_on_use))` (engine.rs 15, registry.rs 10, arena.rs 8, replay.rs 6, lib.rs 2, tests 2); 250-odd `wz_lent` sites in `wz-capi-coop` |

## 2. The target

One region form for every build that fixes its shape, `listen` and `group` among them: the head
of the reservation lays out the application's half, the registry, one set and its rows for each
place of the face table, and the owed tokens' rows; the arena after the head keeps what the open
sizes from the config (links, buffers, pools, read slots). A place's set is written when a face
first takes the place, as the lent spans are today, so the head's pages of the places no face took
stay unwritten on a zeroed memory. `runtime-plan` stays lent until the open's plan is one
`const fn` (`RegionPlan::of`, design 3.6); deleting the lent form is R1b, after part 6. (No
`RegionPlan::of` came to be. On main `RegionPlan` is the type of the plan a region keeps, `arena.rs`
@ `pub(crate) type RegionPlan`, and the `const fn` is `ArenaRegion`'s, `arena.rs` @
`pub const fn of(shape: PlanShape, limits: SessionLimits)`. `runtime-plan` took the region without
it: 3.1, part 6.)

## 3. The six parts

### Part 1: the region set source
- **Change.** A source for the region form beside the lent and on-use ones in `registry/sets.rs`:
  it holds the region's base, its key arena and the session limits; `build(at, place)` zeroes
  set `at` and its `FaceTableRows`, makes it whole by `FaceTables::rowless_over_zero`, places
  that set alone over its rows by `place_region` of `FaceTables::places(set_at, rows_at)`, and
  writes `FaceSet::placed` into the record's place. `Registry::make_set` and `face_places` lose
  their `cfg(any(wz_lent, wz_on_use))`: one call for the three forms. The dial role's face is
  built by `make_set(0, ..)` like every face; `dial_set` goes.
- **The open.** `write_parts` writes no set; the `StateRegion` description stops carrying the sets'
  lines (`REGISTRY_REGION_LINES` loses `FACE_SETS * FACE_TABLE_LINES`); each set's lines are
  walked by its build.
- **Why it is first.** It is compiled and run by today's region builds (`FACE_SETS` is 1 there),
  so it is not code waiting for the flip; it changes no figure but the open's walk.
- **Tests.** A set built at a place holds its rows where the region keeps them and its peer's
  tables are held to the limits (red: a build that skips `place_region`); a face that goes and the
  next face at its place find an empty set (red: a build that does not zero the rows); the dial
  role's face is built through the source (red: a record whose set is not `placed` at row 0); the
  state region's lines name no set (red: the old description).

**Part 1 as built.** The region's source is `registry/sets.rs`' third form
(`SetSource::region`, over the region's `set_rows`, its key arena and the limits): `build(at, ..)`
zeroes the row's peer, writes the set over zero and places that row's description alone
(`row_places(0, rows - row)`) by `place_region`. `Sets` is one form (`of`), `make_set` has no
`cfg`, and the open makes the dial role's set by `make_set(0, ..)` in every form.
`RegistryRegion::faces` takes the key arena and the limits (`RegistryRegion::sets`).
`write_parts` writes the legs alone (a build without `query` has none), and
`REGISTRY_REGION_LINES` is the application's and the legs' lines.
- Removed: `Sets::none`, the sets' loop of `RegistryRegion::places` and of `write_parts`, and the
  `limits` of `write_parts`.
- Tests (`registry/placed.rs`): `the_regions_description_names_no_set`,
  `a_set_made_at_its_place_keeps_its_peers_declarations_in_the_regions_rows`,
  `the_next_face_at_a_place_finds_its_set_empty`. The region's open tests (`tests/region.rs`) cover
  the dial role's set made through the source.

### Part 2: the owed tokens' rows
- **Change.** `Owed::place(at, rows)` takes the offset of its rows, `0` for a plan (lent) as now;
  the region's `RegistryRows` gains the rows of `SESSION_MAX_REMOTE_DECLS` tokens under
  `all(feature = "liveliness", any(feature = "listen", feature = "group"))`, named by the
  registry's description in the region.
- **Compiled where.** The line's new form is compiled by today's lent builds with liveliness and
  faces; the region field only once part 6 flips. So the rows field lands with part 6, or the part
  is written now and its region field kept behind the same `cfg` the flip opens, with a test that
  runs in the first build that has both.
- **Tests.** A region's description places the owed tokens over rows inside the region, no other
  line's (red: rows offset 0 in a region); the lent walk's bytes are unchanged
  (`the_plans_parts_of_the_registry_are_the_lines_of_their_counts`).

### Part 3: the peers' pools
- **Change.** The pools are lent by the same `PeerPools::lent` from the arena after the head, so a
  region set with a peer keeps its rows in them (`keep_rows_in`) as a lent set does; the bound of
  what the faces hold together stays the pool's, one fact for both forms. The pools' bytes join
  the region's arena plan (`FacePeers::pools`).
- **Tests.** Two faces of a region session share the pool and a face that goes gives back its rows
  alone (the lent test `every_face_keeps_what_its_peer_declares_and_gives_back_its_rows_as_it_goes`
  run in the region form).

### Part 4: the read slots and the rooms
- **Change.** `lay_direct_faces` already lays the read slots' rows out for any arena build that
  takes faces; what is left is each site that keeps the dial role's row inline where the session
  takes no face beside it (`LentApart::router`, `SessionLent::router`, `RowPlaces::over`), read
  again under region with `listen`/`group`; `StatePlaces::room_places` is sized by part 1's
  `FACE_SETS` (`MAX_FACE_SETS` where faces come).
- **Tests.** The region form's rooms and read slots hold one row per place
  (`state_places` tests at `MAX_FACE_SETS`).

### Part 5: the region's plan for a session that takes faces
- **Change.** A `ShapeRegion` laid out from `PlanShape::listening` (and a group shape) counts the
  arena's tail for links, buffers, the tx pool, the admission, ports, the pools of part 3 and the
  read slots of part 4; `RegionSet::admitted` compares a config with it as for a dial-only
  region. The ABI's presets that listen state such a region.
- **Tests.** A listening region's plan equals the lent plan of the same shape less the parts the
  head keeps (red: a part counted twice or not at all); a config past the region's faces is
  refused at the admission.

### Part 6: the flip
- **Change.** `table_policy`: `listen` and `group` no longer choose the lent policy
  (`runtime-plan` still does). Each of the 43 region-only sites and the `wz_lent` sites a
  region build with faces reaches are read and moved to the form that holds (faces, pools, owed
  rows, groups' places); part 2's region rows open here.
- **Tests.** The region, listen and group test sets run in the region form (`tests/region.rs`,
  `tests/listen.rs`, `tests/group.rs`, the registry's tests now `cfg(test)` for every form).

### 3.1 State of the parts

Read on main at `9d23f37f95` (2026-12-07), by the names each part changes or deletes. A part is done
when what it changes is on main, withdrawn when it was closed without being built. Paths are under
`crates/wz-capi-coop/src` unless they name a crate.

| part | state | commit | what is on main | left |
|---|---|---|---|---|
| 1 | done | `ffd6992222` | the region's source and one `make_set` for every form (`engine/registry/sets.rs` @ `pub(super) fn region(keys: KeySpace, limits: SessionLimits)`, `engine/registry.rs` @ `pub(super) fn make_set`, no `cfg`); the tests `a_set_made_at_its_place_keeps_its_peers_declarations_in_the_regions_rows` and `the_next_face_at_a_place_finds_its_set_empty` (`engine/registry/placed.rs`). The description part 1 shortened is gone since: `342fd02239` opens the region with no description walked, so `write_parts`, `REGISTRY_REGION_LINES`, `place_region`, `row_places` and the test `the_regions_description_names_no_set` are not in the tree | nothing |
| 2 | withdrawn | none | unsound in the head (5.1), and then without a subject: `c6ba0ebf05` keeps a departed face's place and set until its tokens are retracted, and deleted `OwedTokens`, the owed tokens' rows and `engine/registry/owed.rs` | nothing |
| 3 | done, in the fallback's form | `ac51facda9` | a region whose faces come and go lends the peers' pools from the arena after the head (`engine.rs` @ `wz_session_core::peer_tables::lend_peer_pools(arena.arena_mut(), keys, plan.peers().pools)`, under `cfg(wz_face_spans)`); `PeerPools::lent` is that function now. The test the part names runs in every build that takes faces (`engine/registry.rs` @ `fn every_face_keeps_what_its_peer_declares_and_gives_back_its_rows_as_it_goes`) | nothing |
| 4 | done | `ac51facda9`, `b3d107eaf3` | where faces come the region holds a set and a room's place for each (`engine/registry.rs` @ `pub(in crate::engine) const FACE_SETS: usize = crate::arena::MAX_FACE_SETS;`, `engine/state_places.rs` @ `room_places: [MaybeUninit<Option<RoomPlace>>; FACE_SETS]`), and the read slots' rows are the arena's (`arena.rs` @ `pub(crate) const fn lay_direct_faces`, which stays for that). `LentApart` and `SessionLent` went with `b3d107eaf3`; `RowPlaces::over` went with `5fe7384434` (the `RowPlaces` on main is another type, `engine/reach.rs` @ `struct RowPlaces`). Test: `engine/state_places.rs` @ `fn the_rooms_places_take_the_regions_sets_at_most` | nothing |
| 5 | done | `ac51facda9`, `abac547319` | a listening and a group shape each have a region (`arena.rs` @ `pub const fn listening`, `pub struct ShapeRegion`, `fn admitted<E: EndpointList>` of `RegionSet`), and the pico ABI's presets state them (`crates/wz-capi-pico/src/session.rs` @ `Some(listener_shape(limits, true, policy))`, `Some(group_shape(limits, policy))`). The lent plan the part's first test compared with is gone (R1b); what holds a region's plan now is the walk of the same config (`tests/arena.rs` @ `fn the_walk_of_a_config_lays_out_the_region_of_its_shape`), with `fn a_listeners_shape_is_the_shape_of_its_config`, `fn a_group_members_shape_is_the_shape_of_its_config` and the refusal `fn a_config_past_its_faces_or_handshakes_is_refused_by_name` | nothing |
| 6 | done | `ac51facda9` (`listen`, `group`), `b0dbc76e2f` (`runtime-plan`) | two policies, the region and on-use (`crates/wz-capi-coop/build.rs` @ `fn table_policy()`); `runtime-plan` is the region with its arena laid out after the head from the config, not a policy | nothing |
| R1b | done | `65ac5d1322`, `3108c67864` | no `wz_lent`, `LentHold`, `SessionLent`, `PartsAt` or `Registry::init_at` in the tree | nothing; see below for the names its lists gave it that stand |

Totals: 6 done, 0 partly, 0 open, 1 withdrawn. Nothing of R1 is left to start.

Four names that section 4 and "R1b, recomputed" (5.1) list as R1b's to delete are on main, each as
what the fallback keeps, not as the lent form:

- `lend_session` (`engine.rs` @ `fn lend_session<L, C, Abi>(`) is the open's one body in every form.
  Since `b3d107eaf3` it writes each part at the engine's place; the name outlived the form.
- `SetSource::reserved` (`engine/registry/sets.rs` @ `pub(super) fn reserved(`) is the source of a
  region whose faces come and go: a place's span, lent at the place's first face.
- `TableLender` (`crates/wz-session-core/src/bounded.rs` @ `pub struct TableLender`) lends those spans
  and the groups' members' rows (`engine.rs` @ `let mut lend = TableLender::new(arena.arena_mut());`).
- `lay_direct_faces` lays out the read slots' rows of a session that takes faces (part 4).

## 4. Order

1, then 2 (its line form), 3, 4, 5, then 6 with 2's region rows; each its own commit, each built on
the integration branch before the next. After the measurement of 5.1 the flip keeps the faces' rows
in arena spans (the fallback), so parts 2 and 3 are the lent form's owed rows and pools kept, not
written again for the head. R1b (lent form deleted: `lend_session`, `LentHold`,
`SessionLent`, `Registry::init_at`, the lent `SetSource`, `TableLender` uses of the open) waits
for `RegionPlan::of` to take `runtime-plan`. As landed it waited on no such function, and three of
those names stand (3.1).

## 5. The measurement R1 needs before it is kept

The question (design 5.2): what the region form costs a host's resident pages, now that the head
holds a set and its rows for every place of the face table.

- **What.** The resident bytes of the session's reservation (head and arena, one mapping by
  `HostPages`) read from `/proc/self/smaps` by the mapping's address, and the process's VmHWM,
  at four points: after the open; after one face came; after `max_faces` faces came; after they
  all went. Session: the ABI's listening preset, `max_faces` at `caps::MAX_FACES`, no group, and
  a group preset apart.
- **Arms.** The lent form at the base of part 6, and the region form after it; each over
  `HostPages` (zeroed) and over the allocator's memory (`reserves_zeroed` false, whose head is
  written zero whole at the open: that arm's figure is `size_of::<StateRegion>()` resident by
  construction and is reported, not gated).
- **Gate.** Over `HostPages`: the region's resident bytes after the open are at most the lent
  form's plus one page, and after `k` faces at most the lent form's after `k` plus one page; the
  perf matrix's VmHWM cells (`docs/size/win-budget/rss.md` section 1) do not rise. If the gate fails,
  the sets' rows stay in arena spans after the head (the lent spans) while the sets' headers move
  to the head, and the measurement is read again.
- **Where.** A host probe of `wz-capi-pico` beside `perf_probe.c`'s `print_usage`, or a `std`
  test that reads its own smaps; run by the main session on the integration branch (this lane
  runs nothing). The figures go in `docs/size/win-budget/rss.md`.

### 5.1 The measurement, read, and the fallback taken

Read with `crates/wz-capi-pico/tests/region_pages.rs` (`1f8b29c56f`) on a Linux host, the library
`--no-default-features --features os-host,peer,multi-thread` (no liveliness, so the flip built
without part 2; the default features name `config-policy` and so `runtime-plan`, the lent form in
both arms), the flip as first written: `listen` and `group` choosing the region, the region
keeping a place, a row and the row's tables' rows for every face the build admits
(`FACE_SETS = MAX_FACE_SETS`). Bytes of the listening peer's reservation, its resident pages read
from `/proc/self/pagemap`:

| form | `MAX_FACES` | reserved | resident at open | one face | ten faces | all left |
|---|---:|---:|---:|---:|---:|---:|
| lent (`1f8b29c56f`) | 1000 | 266,240 | 65,536 | 77,824 | 90,112 | 90,112 |
| region, rows in the head | 10 | 315,392 | 65,536 | 77,824 | 114,688 | 114,688 |
| region, rows in the head | 20 | 356,352 | 69,632 | - | 122,880 | - |
| region, rows in the head | 1000 | 4,362,240 | 73,728 | - | 122,880 | - |

- A place of the head with its rows is 4,096 B of reservation at this feature set, so a build's
  default bound of 1000 faces is some 4 MB a listening session; the twin's features add rows to
  each place.
- The gate fails: ten faces hold 114,688 B against the lent form's 90,112 (six pages over, the gate
  one). A place's rows lie at the build's caps, so a face's writes reach more pages (about 4.9 KB a
  face against 2.5 KB at the config's counts).
- Part 2 is unsound in that shape: a face's peer tokens' rows lie in its place, which the next face
  at the place takes, so a table of tokens split off as its face goes would name rows another face
  writes. The lent form's split-off is sound only because those rows lie in the session's pools.

**The fallback, taken (the main session's word).** The head holds, for every face the build admits,
the place and the set's header (the row and its tables, holding no row); the rows of the faces'
tables lie in arena spans after the head, lent at the open by the config's counts, and what a peer
writes by its own choice in the session's pools, as the lent form does. So a set is made over its
place's span (the lent `SetSource`), the owed tokens' split-off keeps its rows in the pools, and a
config that asks more faces than the build admits is refused at the open by both numbers. The
probe is read again on the flip in this shape: the gate is the lent form plus one page, and the
head's bytes per place are reported.

**The fallback, measured** (`ac51facda9`, the same probe, lent arm at `1f8b29c56f`). Bytes:

| features | form | `MAX_FACES` | reserved | resident at open | one face | ten faces | all left |
|---|---|---:|---:|---:|---:|---:|---:|
| os-host, peer, multi-thread | lent | 1000 | 266,240 | 65,536 | 77,824 | 90,112 | 90,112 |
| os-host, peer, multi-thread | region, rows in spans | 1000 | 1,400,832 | 65,536 | 73,728 | 90,112 | 90,112 |
| os-host, peer, multi-thread | region, rows in spans | 10 | 290,816 | 65,536 | 73,728 | 86,016 | 86,016 |
| the twin's | lent | 1000 | 446,464 | 147,456 | 167,936 | 225,280 | 225,280 |
| the twin's | region, rows in spans | 1000 | 2,863,104 | 155,648 | 163,840 | 229,376 | 229,376 |
| the twin's | region, rows in spans | 10 | 507,904 | 143,360 | 155,648 | 217,088 | 217,088 |

- The head's bytes for each place (its record and its set's header): 1,121 B at the first features,
  2,379 B at the twin's (the reservation from 10 to 1000 faces over 990 places), so a build's
  default bound of 1000 faces reserves some 2.4 MB at the twin's features.
- The gate (the lent form plus one page) holds at every point at the preset's bound (`MAX_FACES`
  10, `WZ_LIMITS_ZENOH_PICO`), below the lent form at each, and at the build's default bound after
  any face; at the open the twin's region at 1000 places is two pages over the lent form's. No
  place is written at the open (one word a place would make some 580 pages resident), so the two
  pages are where the touched parts of a head 2.4 MB longer fall on pages.

**The main session's word on the reading** (2026-12-02): 2.4 MB of reservation for 1000 places is
under the bound it set, so the head is reserved and committed whole; reserving it and committing a
place's pages as the place is first taken waits for a build whose number is past that bound.

**The open at 1000 places, read page by page** (the probe's `map` lines, `6351ccd950`; the
reservation's resident pages at the open by page index, the twin's features):

| arm | pages | held |
|---|---:|---|
| lent (`1f8b29c56f`) | 36 | 0, 36-37, 39-59, 72, 98-108 |
| region, 10 places | 35 | 0, 2-3, 44-45, 81, 83-101, 114-123 |
| region, 1000 places | 38 | 0, 2-3, 617-618, 653-654, 656-676, 689-698 |
| region, 1000 places, rooms' field cut to 16 places | 36 | 0, 3, 617-618, 653-654, 656-675, 689-698 |

- The places lie between page 4 and page 616 of the region at 1000: none of them is held at the
  open, so the open writes nothing for each place nor across the head.
- From 10 to 1000 places every run after the places moves by 572 to 575 pages, and the run of the
  head's later parts and the arena's start (83-101 at 10 places) covers two more pages at 1000.
- The same open over a head some 13 KB shorter (the rooms' field cut, a measurement taken back)
  holds 36 pages, two fewer, and page 2 and page 676 are gone from the runs while no run moves.
  The writes are the same; where the head ends falls elsewhere on a page, so the head's last
  writes and the arena's first fall on two more pages or two fewer. The extra pages at 1000 are
  placement, and the gate's miss at the open at the build's default bound is that placement.

**The probe's arms pinned to the preset's limits** (2026-12-02). From `58ae722d86` a pico session
opens at the build's values, so a probe run at the host's defaults opens another session than the
lent arm at `1f8b29c56f` did. The arms are therefore built at the pico preset's resolved build
(`--no-default-features --features os-host,link-udp,scout,peer,multicast-transport,query,queryable,
liveliness,liveliness-get,multi-thread`, `WZ_LIMIT_MAX_TASKS=11 MAX_FACES=10 MAX_ACCEPT_PENDING=1
RX_POOL_BUFFERS=2 TX_POOL_SLOTS=2 APP_LINK_QUEUE_BYTES=2050 UDP_PORT_SLOTS=10`), the probe's own
commits taken onto each arm. Bytes the process wrote:

| arm | reserved | open | one face | ten faces |
|---|---:|---:|---:|---:|
| lent (`1f8b29c56f`) | 389,120 | 106,496 | 122,880 | 167,936 |
| region, rows written at the open (`ac51facda9`) | 442,368 | 110,592 | 122,880 | 176,128 |
| region, rows made as faces come, the merged lanes in (`80a8ca3ed9`) | 479,232 | 102,400 | 114,688 | 204,800 |

- R1's own cost, the two arms of one era: one page at the open, none at one face, two pages at
  ten faces, one past the gate.
- The merged lanes after the flip (the gets on rows and plans, the session's waits) add seven
  pages more at ten faces, about 4 KB a face, while the open writes no row but the dial role's.

**A face's place beside its set's span** (`50051f0f0e`). The region's head keeps no place of a
face. Each place lies in the arena right after the span its set is lent its rows from, all of them
in one run lent at the open and written by nothing until a face first takes the place
(`Sets::face_table`). The dial role's span is the run's first, so a session that dials nothing
leaves it out. The face table's own word for each place (its kind) is the head's index. Measured
at the preset pin, the bytes the process wrote, the lent arm at `1f8b29c56f`:

| arm | places | reserved | open | one face | ten faces |
|---|---:|---:|---:|---:|---:|
| lent (`1f8b29c56f`) | 10 | 389,120 | 106,496 | 122,880 | 167,936 |
| region, places in the head (`80a8ca3ed9`) | 10 | 479,232 | 102,400 | 114,688 | 204,800 |
| region, places beside their spans (`50051f0f0e`) | 10 | 466,944 | 98,304 | 118,784 | 204,800 |
| lent (`1f8b29c56f`, opens at the preset's open values) | 1000 | 397,312 | 122,880 | 135,168 | 176,128 |
| region, places in the head (`a72a793457`) | 1000 | 26,996,736 | 110,592 | 131,072 | 212,992 |
| region, places beside their spans (`50051f0f0e`) | 1000 | 26,992,640 | 114,688 | 131,072 | 212,992 |

- Against its parent the change is neutral in pages: one page more or fewer at the open and at one
  face, none at ten faces, at both bounds. The head's run of places (pages 334-337 at 1000) is
  gone; a face's place and its span now lie in the arena's run (pages 3921-3937 at 1000).
- The ten-faces point stays past the gate against `1f8b29c56f` (204,800 against 172,032 at 10
  places). Against the lent arm with the same merged lanes in (`4d4870a210`, 200,704 at ten
  faces, the same pin) the region is one page over, inside the gate. The rest is what the merged
  lanes write as faces come (`58ae722d86`'s tables at the build's bounds among them), which the
  lent form wrote at the open.
- Twin `.text` on pc2: 605,324 at `80a8ca3ed9` and at `50051f0f0e` (symbols -2 B).

**R1b, recomputed.** What stays for the faces' rows: the lent set source (`SetSource::reserved`,
`build`, 719 B on the twin at `3c97f5f212`), the pools' lend and the table lender's walk of a set
(`TableLender` 481, `lend_seqs` 119, the pools' part of `PartsAt::init`). What R1b still deletes:
the lent form of the application's half and of the legs (`PartsAt::init`'s other lines, of its
3,221), `LentHold` (its drop 354), `SessionLent` and the lent branches of the open
(`lend_session`, 4,547 whole), `lay_direct_faces` and the lent policy's own bodies. The estimate
moves from -10,000 to -14,000 to -3,000 to -6,000 on the twin, to be read at R1b's SHA.

**R1b, read at its SHAs** (`65ac5d1322`, `3108c67864`). The first deletes every item of the
form that lent every table at the open (`wz_lent`): its open's branches, `PartsAt`, the
registry's lent lines and parts, the plan's lent row groups, and the lent-only tests. The second
drops the arena parts no form lays out any more. No build had emitted `wz_lent` since the region
took `listen`, `group` and `runtime-plan`, so none of that code was compiled: the twin's `.text`
is 605,324 at `25810a5b77`, at `65ac5d1322` and at `3108c67864` (symbols 0 B), and the probe's
readings at the preset pin are the same at all three (10 places: 98,304 / 118,784 / 204,800;
1000 places: 114,688 / 131,072 / 212,992). The estimate of -3,000 to -6,000 B was the lent twin's;
the flip already took it.

## 6. What this note does not claim

- That sections 1 to 4 were built or measured when written: their estimate is the design's. The
  figures of 5.1 are the main session's measurements, at the SHAs named there.
- That part 5 is one commit: the group shape may need its own.
- That the 43 region-only sites are all the flip touches: the count is of one `cfg` spelling.

## Appendix A. The merge of main at `2ba62534de` (`2aa9a8de22`)

The branch at `348aeae98a` and main at `2ba62534de` (406 commits, base `0438702dbb`) met in
22 files and 92 hunks. Where the branch's design replaces main's structure, the branch's stands,
and the intent of each fix main made under the structure it replaced is carried onto the
branch's: its tests are ported where the structure they test still exists. The follow-up merge
`86fbdeda55` takes `dcb03b87bf`, whose 12 commits touch no crate.

Session core:

- `get_legs.rs`, `get_legs/tests.rs`: the branch's. The legs are a column of a get's row, so
  `GetLegs` is gone, and with it the place `7ae3d6dd34` gave its holders; that change has
  nothing left to land on, and its test tested `GetLegs`.
- `declare/liveliness_subscriber.rs`, `reply.rs`: main's `cfg` of `MappingSpaces`. It reads
  `any(alloc, all(storage-profile, ..))` where the branch reads `all(storage-profile, any(alloc,
  ..))`; `alloc` implies `storage-profile`, so the two name the same builds.
- `multicast_reply_sink.rs`: the branch's doc, with main's "has no means to carry".

Runtime:

- `session-lwip/session_drive.rs`: main's `unsafe { owner.reference() }` and its SAFETY note
  (`CellOwner::reference` became unsafe on main), with the branch's `(actions, hold, _key)`.
- `runtime-coop/group_transport.rs`: the doc names both `holds_input` and main's
  `rest_input_wait`.
- `runtime-coop/owned_session.rs`: main moved a session's gate from the actions' cell into a
  table of the runtime (`gates::RuntimeGates`). `GatedActions` keeps main's form, the actions
  and a count on that table, under the branch's `held-sessions` gate. `held_actions` takes the
  gate's place from a new table (`new_gates`), and keeps the branch's owner and key path.
  `owned_actions` uses main's `OpenedLink::into_parts`. The test reads the pump through main's
  unsafe `reference`. `CellRc` moved under `held-sessions`, the only build that claims a cell.
- `runtime-coop/session_runtime.rs`: the branch's `GatedHold<D, N, W, G>`. Its `G` now
  defaults to main's `GatesRef`, which keeps the gate's table past the retire. The hold that
  owns the actions' cell passes the owner as `G`.
- `runtime-coop/transport/state.rs`: main's `ActionsCell<R, T>` (no gate inside). The branch's
  owner fields stay, and the owner type is `CellOwner<ActionsCellOf<T>, ..>`. The hold is
  `GatedHold::new(held, actions_owner)`, and its SAFETY note names the session's gate table.
  `runtime_impl.rs` names main's new `gates` field in the pattern that proves every field
  written.

Ports and extensions:

- `capi-port/engine.rs`: the branch's doc, with main's link to `Refusal::NotBuilt`.
- `ext-pubsub/advanced_subscriber/host.rs`: the branch's `scope: Option<CallScope>` beside
  main's `base_keyexpr: &str`. In `host/tests.rs`, the callback walks the column route (the
  branch's) over main's `RowSink`, and keeps its `stands` check, the fix for a sample handed
  to a row retracted since.

The engine (`wz-capi-coop`):

- `engine/registry.rs`, hunks 1 to 6: the branch's region form of the face sets. Hunk 7 takes
  main's test `the_face_table_holds_its_members_rows_apart`. Main's `958e86c584` lends a
  group's members' rows apart from the faces. Here that is `FacePeerRows`
  (`PeerRows<GROUP_PEERS, FACE_PLACES, FacePolicy>`), lent from the arena beside the sets.
  `Sets::face_table` gave way to `Sets::write_face_table`, which writes the table at its place
  with those rows (`FaceTable::write_in`). `FACE_PEER_ROW_BYTES` sizes their part of the plan.
  Main's `take_pending_final_rids` is gone with its import.
- `engine.rs`, 18 hunks: the branch's `EngineHalf`, seat and legs column. Main's facts are
  ported onto it:
  - `reply_keys` and `longest_key` (`b0692ad8e2`) in `link_tables` and the reader's setup;
  - the session's `row_gates` table (a `_row_gates` field written at the open, and a group's
    joining takes `new_gates`);
  - `tie_links_by(wire, policy.link_tie_order())`;
  - `lock_called()` at the sites off a message's path;
  - `message_reading(&faces)`.
  
  Main's `next_face_on` is taken whole. `RoundOwners` names main's `ActionsCell` in place of
  the branch's `TaskActionsCell`. `wake_left_to_groups` reads the wake and the clock's mover off
  `self.engine`, where the branch keeps them.
- `engine/direct.rs`, 23 hunks: the branch's reader's seat (`ReaderOwn`, `wait_on_kept`,
  `KeptPass`). Main's `8911bd5795` waits on a bool and reads the due late, through
  `pass_wait_due` inside `pump_wait`. Main's `22afc9c625` adds `ReadyRun`, `PassReading` and
  `QuietPass`, lent from the pump's run: `quiet_reading`, `kept_pass` and `wait_on_kept` carry
  the ready entries, and `KeptPass::Served` holds the `PassReading`. Main's group fix
  `awaited_alone` reads `core.engine.groups`, and the rest after a group read is
  `rest_groups_on_their_input`.
- `engine/group.rs`: the branch's `pace: PaceRef` beside main's `gates: GatesRef`. Main's
  `rest_input_wait` reaches the place through the branch's row (`self.row.place`).
- `engine/query.rs`: both `cfg`s joined,
  `all(test, queryable, any(wz_face_spans, all(wz_on_use, std, liveliness, any(listen,
  group))))`.
- `engine/registry/described.rs`, `tests/arena.rs`: the branch's. The plan's test of the face
  table's peer rows is gated `all(group, wz_face_spans)`, the only form that lays them.
- `arena.rs`: `FACE_PEER_ROWS` lays the members' rows where a group's faces take spans, and
  `FacePeers` is a part of that form alone.
- `tests/column.rs`: main's sim world (`Sim::new(SEED)`, `stand_in`, `steps_until`). The
  branch's three side-row tests are moved onto it, and the one that sends its router nothing
  binds `_router`.
- `form.rs`, `form/one_thread_lock.rs` (no conflict; a red the merged tree showed). With main's
  in-turn session lock, a `threads` build that keeps the round takes neither `LockForm::lock`
  nor `try_lock`, and its `-D warnings` check failed. Both are now gated on the builds that
  call them: one thread, the direct read's slots, and the form's tests.

Gate file: `scripts/lib/limit_read_gate.py` lists no `QUERY_LEGS` (main's) and no
`SNAPSHOT_LEGS`. The column replaced both constants, so both entries had no site left to
read.

Checked at the merge (`cargo check --tests`, one crate per command):

- every coop form A to S;
- `wz-runtime-coop`: default, `session-unicast,alloc` with and without `held-sessions`, and
  all features;
- `wz-session-core`: default and all features;
- each of: `wz-ext-pubsub`, `wz-capi-port`, `wz-session-lwip`, `wz-capi-core`,
  `wz-runtime-tokio`, `wz-runtime-posix`, `wz-session-mcu`, `wz-mcu-session-acceptor`,
  `wz-admin`, `wz-conformance-build`, `wz-capi-c`;
- `wz-capi-pico`: default and the preset's features.
