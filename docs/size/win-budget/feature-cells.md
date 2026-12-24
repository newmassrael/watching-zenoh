# Feature cells: the Windows doors over budget, attributed and closed

The all-doors DLL is held, door by door, against the like-for-like library without that door
(`scripts/lib/pico_windows_package.py --size-features`, rows `pico-api-windows-WIDTH-with-DOOR` of
`deploy/pico_host_ceiling.json`): each door's bytes over `host-peer` (`LIKE_PROFILE`) are held to
a budget the owner approved (2026-11-28, `docs/c-abi-migration/arch-win-ext.md` section 7.2). The
reading of int-dll-1202 (`01a607cafd`, pc3-win) put eighteen rows over their budget, which keeps
the DLL from being released. A budget is not raised and a row is not moved: each door's bytes are
taken back until it fits. This note states, before any code, what each cell must read to be
accepted, what is believed to put it over, what each fix is expected to leave, and how that is
confirmed; it then records the Linux readings before and after each fix.

## 1. What a cell must read to be accepted

- **The verdict is the Windows row.** A cell is closed when `--size-features` on pc3-win reads the
  door's bytes over `pico-api-windows-WIDTH` at or under its budget at both widths, built from a
  commit that carries the fix. The main session takes that reading; this lane names the commit.
- **The Linux reading is the attribution and the pre-check.** The same build on
  `x86_64-unknown-linux-gnu`, host-peer's features with and without the door, read by symbol and
  by section (section 5). Linux and Windows differ in bytes (unwind data, the PE's per-function
  `.pdata`, the linker), not in what a door adds, so a fix is judged on Linux first: the door's
  Linux delta must fall by about what the fix was expected to take.
- **Behaviour does not change.** Every fix keeps each door's observable behaviour; it is held by the
  touched crates' own tests (`cargo test` of each crate, one crate per command), `clippy
  -D warnings` of each, and a build without the door that still compiles.
- **Structure, not diets.** A fix removes a second copy of work another layer holds, a second
  instance of a generic body a door's type made, or machinery the door's work does not need (a
  general-purpose sort, a formatter, an ordered map). It does not trade a byte for a run-time cost on
  the session's per-message path in a build without the door.

## 2. The cells

Measured (int-dll-1202 `01a607cafd`, pc3-win) and budget, in bytes the door adds over
`pico-api-windows-WIDTH`; Linux is this lane's reading of the same door (section 5: `.text`,
`.rodata` and `.data.rel.ro` the door adds, unwind data apart), at `bbee609a95`.

| door | x64 measured | x64 budget | x86 measured | x86 budget | Linux adds |
|---|---:|---:|---:|---:|---:|
| app-transport | 86,704 | 24,000 | 81,676 | 23,000 | 84,152 |
| config-policy | 41,124 | 12,000 | 36,068 | 11,000 | 42,512 |
| config-document | 31,576 | 22,000 | 25,888 | 20,000 | 29,724 |
| shared-key-ids | 25,208 | 11,000 | 21,912 | 10,000 | 25,040 |
| time-base | 16,040 | 5,000 | 15,432 | 5,000 | 15,776 |
| remote-declaration-watch | 15,560 | 7,000 | 14,116 | 7,000 | 10,784 |
| device-requires | 11,328 | 4,000 | 9,652 | 4,000 | 9,960 |
| switch-doors | 11,404 | 9,086 | 12,812 | 11,357 | 8,464 |
| e2e-supervision | 8,836 | 8,000 | 9,568 | 8,000 | 6,208 |

A door that implies another door held apart is read over the library with that door, not over
`host-peer` (`case_bases` in `pico_windows_package.py` as int-dll-1202 has it, owner 2026-12-03):
its row counts its own bytes and none of the door it brings. Of the nine, only config-document has
such a base (it implies config-policy); its Linux figure is the library with both less the library
with config-policy (72,236 - 42,512), the same rule as its Windows row. Every other door here
implies no door held apart and rides on none, so its base is `host-peer`.

## 3. Each cell: cause, fix, expected, confirmation

The causes are the Linux symbol diff's (section 5), placed by body (generic arguments folded) and,
where a body was new, by its source lines. "Expected" is the door's bytes after the fix, Linux and
then Windows x64 by the same ratio as today.

### 3.1 shared-key-ids (Linux 25,040; budget 11,000 / 10,000)

- **Cause A, the sort.** `sorted_places` (`wz-session-core/src/shared_key_ids.rs`) orders the
  dictionary's places once per handed dictionary with `slice::sort_unstable_by`, which links the
  standard library's whole pattern-defeating quicksort for one element type: `quicksort` 5,823,
  `ipnsort` 397, `heapsort` 259, `median3_rec` 244, `insertion_sort_shift_left` 151 (6,874 in
  all). The dictionary is sorted once, at a door or an open, and is bounded by
  `MAX_SHARED_KEY_IDS`: it needs an O(n log n) sort with no allocation, not a tuned one.
- **Fix A.** One in-place heapsort of the places through the `dyn` comparator the function already
  takes (one body of a few hundred bytes), the order and the duplicate checks after it unchanged.
- **Cause B, the send's choice at every site.** `LinkKeys::key_wire` and the reply's mirror are
  inlined at the send paths (`send_reply_parts` +1,098, `hand_request` +1,068, `tell_value` +967,
  `assemble` +760, `place_link_session` +580, `pump` +451): 5,268 in the engine.
- **Fix B (SK1).** The key-wire choice and the reply's mirror each one out-of-line body the send
  paths call.
- **Where the sort runs.** Four times each time a dictionary is handed over: twice in
  `dictionary_faults` (by id, by key) and twice in `KeyIds::from_given` (the rows by id, the index
  by key), from `zext_config_set_key_ids` and from the document's `key-ids` member, at a door or an
  open and never on a message's path. `n` is the entries the program hands, checked against
  `MAX_SHARED_KEY_IDS` (default 256) after the checks, so a dictionary of the limit's size is
  sorted in at most about 2 n log2 n = 4,100 comparisons a sort; a larger one handed in is sorted
  before it is refused. The heapsort's comparisons are O(n log n) in every order, where the
  quicksort's are on average about half that: a cost at the door, not on the session's path.
- **Expected.** A: Linux about 18.5 KB. A and B: about 15 KB; the rest is the dictionary's checks
  (`KeyIds::from_given` 3,033) and the doors (1,061), read again after B.
- **Confirmation.** Linux: no `core::slice::sort` symbol in the door's library; the door's delta.
  Windows: the row.
- **Read after A and B.** A took 7,040 (25,040 to 18,000) and no sort of the standard library is
  linked. B took 480 more (17,520): the send sites' growth is not the choice inlined but each
  site's own use of what the choice answers, the reply's mirror read under the link's lock in
  `send_reply_parts` (+1,098, of it `LinkKeys::reply_key` 302 and the writer's key 315), the
  request's note (`note_requests` 890) and the per-link forms (`KeyIdsAtOpen::forms` 737,
  `set_link` 423). What remains: the dictionary's build and checks (`from_given` 3,033,
  `sorted_places` 668, `id_of` 297, the doors 1,061), about 5 KB at the send and receive sites,
  about 2.5 KB at the open (`assemble` 760, `open_request` 716, `place_link_session` 580,
  `z_open` 496). 11,000 needs about 6.5 KB more, which no single body holds: it is read again with
  the Windows row of B.

### 3.2 config-policy (Linux 42,512; budget 12,000 / 11,000)

- **Cause A, the open-time arena.** The feature turns on `wz-capi-coop/runtime-plan`
  (`wz-capi-pico/Cargo.toml`, `config-policy`) because "a stated limit sizes the session's arena".
  But config-policy states no limit: no profile states one (`wz-session-core/src/policy_document.rs`,
  "No profile states a limit"), and a limit is stated only by `config-limits` or the document's
  `zext/limits` member. What it brings: `ArenaPlan::lay_out` 2,244, `OpenRegions::admitted` 1,665,
  `entity_rows`, `pool_rows`, `peer_rows`, `count` and the rest of the walk (6,473 in
  `wz_capi_coop::arena`), and the engine's opens over a counted plan (`look` +1,935, `leg_refused`
  1,350, `lend_session` +1,412, `get_on` +865: 6,827 in the engine). The one policy that changes
  a session's shape, `held-publish-drop` (`keeps_handed`, `wz-capi-coop/src/arena.rs`), has two
  values; a build can lay out the region of each when it is compiled, as it lays out each shape it
  opens.
- **Cause B, the limit tables.** The resolution links the generated tables of every limit
  (`SESSION_LIMITS` 5,112, `RUNTIME_LIMITS` 720, `CAPACITY_LIMITS` 656) and the limit layer of
  the resolution (`LimitSet`, `FoundLimit`), which only a build that can state a limit reads.
- **Cause C, the names.** `POLICIES` 1,904 and the policy and profile name pairs: `.data.rel.ro`
  11,568 on Linux, pointer-sized `&str` pairs (`arch-win-ext.md` CP1).
- **Fix A.** `runtime-plan` turned on by what can state a limit (`config-limits`,
  `config-document`), not by `config-policy`; a policy that changes the shape chooses among
  regions the build laid out for each of its values.
- **Fix B.** The limit layer of the resolution behind the feature that states limits; config-policy
  alone resolves policies and the profile.
- **Fix C (CP1).** The names as one string and a table of offsets.
- **Expected.** A: about -13 KB; B: about -7 KB; C: about -4 KB on x64 (less on Linux and x86):
  Linux about 18 to 20 KB after all three; the remaining resolution (`resolve_under_into` 2,370,
  `write_layer` 922, the doors 1,140) read again then.
- **Confirmation.** Linux: no `ArenaPlan::lay_out` and no `SESSION_LIMITS` in the door's library;
  config-document's and config-limits' libraries still carry both. Windows: the row.
- **Read after A and B.** 42,512 to 22,456 (text 15,808, `.rodata` 1,608, `.data.rel.ro` 5,040).
  A config that states no limit opens by the build's regions (`PlanFrom::Regions`), laid out when
  the build is compiled under each value of `held-publish-drop` the build allows
  (`arena::under_each_held_publish_drop`, two layouts of each shape where a shape reads the
  policy); `runtime-plan` is turned on by `config-limits` and `config-document`, which state
  limits; the open resolves the policies alone (`policy_document::resolve_policy_into`), so no
  table of the limits is linked. What remains: the engine's bodies that read a policy the build
  now lets a config select (`look` +1,935, `leg_refused` 1,350, `get_on` +865,
  `session_zid` +730, `write_lent` +627: about 6.3 KB, each a branch the build folded while
  the policy's domain was one value), the table and its names (`POLICIES` 1,904 in `.data.rel.ro`
  with the names' pointers, C), `write_layer` 922, the doors 1,012, `z_open` +1,847.
  12,000 needs C and about 5 KB of the engine's reads of a selectable policy.

#### 3.2.1 The names (CP1)

- **Read before.** 23,552 on Linux at `0fce5e4029` (text 16,800, `.rodata` 1,592,
  `.data.rel.ro` 5,160). Of `.data.rel.ro`, the profiles' statements are 2,240 (two profiles of 35
  statements, each two `&str` of 16 bytes) and `POLICIES` is 1,960 (35 rows of 56 bytes, an id and
  a slice of value names each); the policy and value names themselves are in `.rodata` once.
- **Step 1, a profile is a set.** A profile's statements are the set the resolution reads
  (`PolicySet`, a byte a policy), evaluated when the build is compiled from the same declaration
  (`PolicySet::declared`); a constant assertion compares the set's count with the profile's
  statements, so a statement whose policy or value the build does not have refuses the build.
  The statements a reader lists are the set's, by the ids of `POLICIES`.
- **Step 2, the names by offset.** The ids of the policies and their values as one string and a
  table of offsets, with the one lookup from a name to its row and from a row to its name kept
  where `POLICIES` is.
- **Expected.** Step 1 about -2.2 KB, step 2 about -1.9 KB on Linux (more on x64, where each
  `&str` is 16 bytes too, and less on x86).
- **Read after step 1 (`d40d2141da`).** 23,552 to 21,360 (`.data.rel.ro` 5,160 to 2,968; text
  and `.rodata` as they were): `PROFILES` holds two sets of 35 bytes and their ids, and no
  statement is linked.
- **Read after step 2 (`2b925a65d5`, `7f88c273dc`).** 21,360 to 20,480 (`.data.rel.ro` 2,968 to
  1,512, text 16,800 to 17,216, `.rodata` 1,592 to 1,752). A policy's names are one text of its
  own (`PolicyValue::NAMES`, its id and each value after a NUL, checked against `POLICY` and
  `IDS` when the row is made); a row holds that text and two counts, 40 bytes where it held 56,
  and no array of value names is linked. The reads are one body each (`PolicyEntry::id`,
  `ValueNames::get`, `ValueNames::place_of`); `PolicyEntry::is_named` is the one comparison of
  a policy with an id. One text for every policy with a row of offsets was not taken: the tests'
  own value types make rows the build's text does not hold, and the row would fall 8 bytes more.
- **Measured and not taken.** `is_named` out of line: +2,608 (the resolution's callers grew
  around the call).
- **Confirmation.** `wz_config.py --check` and `sce_feature_model.py --check` green with the
  generator's change; a reader of a profile gets the same statements in the order of `POLICIES`;
  a document naming a profile resolves to the same policy as before.

### 3.3 config-document (Linux 29,724 over config-policy; budget 22,000 / 20,000)

- **Cause.** Beyond config-policy: `DocumentRows::read` 6,019 and `read_limits` 2,928
  (`wz-capi-pico/src/config_policy.rs`), `compose_document` 3,182 and `compose` 2,233 (two
  composition bodies), the JSON5 lexer 6,008 (`skip_value` 2,396, `walk_string_body` 1,826),
  `zext_runtime_limits_document` 2,010, `parse_owned_address` 1,082, `core::fmt::write` 424
  (a member written through `fmt::Write`).
- **Fix.** config-policy's fixes A and B move the open-time arena and the limit tables from
  config-policy's row into this one (the document states limits, so it needs both): about +13 to
  +20 KB here, which this door's own steps must pay for. Then CD1 (one pass
  of the lexer into the statements, one composition body) and the address written without
  `core::fmt`.
- **Expected.** Per the reading after config-policy's fixes; not estimated before it.
- **Confirmation.** Linux: the library with both doors less the library with config-policy;
  Windows: the row.

- **Read after config-policy's A.** The open's walk of a plan moved with `runtime-plan` from
  config-policy's row to this one: 29,724 to 49,844 over config-policy (72,236 to 72,300 over
  host-peer, the library itself unchanged). A document states limits, which size the session's
  arena, so the walk is this door's.

#### 3.3.1 Acceptance: what the row must read, and why

- **Target.** Linux at most 20,000 over config-policy. The Windows rows of int-dll-1202 read
  1.062 (x64, 31,576) and 0.871 (x86, 25,888) of the Linux 29,724 of the same build, so 20,000 is
  about 21,240 on x64 (budget 22,000, 760 to spare) and about 17,420 on x86 (budget 20,000). The
  ratio is read again on the commit that reaches the target; a ratio that moved past 1.10 moves
  the Linux target down to keep x64 under 22,000.
- **What the 49,844 is, at `a52b7fef64`** (bodies of the door's library less config-policy's):

  | part | bytes | bodies |
  |---|---:|---|
  | the document's reader | 10,059 | `DocumentRows::read` 6,019, `read_limits` 2,928, `next_member` 777, `read_owned_address` 335 |
  | the composition | 7,409 | `compose_document` 3,946, `compose` 2,233, `compose_snapshots` 1,230 |
  | the open's walk of a plan | about 7,350 | `ArenaPlan::lay_out` 2,244, `RegionSet::admitted::<Counted>` 1,665, `lend_session` +1,412, `entity_rows` 745, `pool_rows` 601, `count` 395, the rest of `arena` about 1,300, `assemble` -1,001 |
  | the JSON5 lexer | about 6,900 | `skip_value` 2,396, `walk_string_body` 1,826, `number` 633, `number_as_u64` 591, `eq_str` and its writer 563, `member_name` 411, `skip_trivia` 312, `string` 225 |
  | the limits' tables | 6,488 | `SESSION_LIMITS` 5,112, `RUNTIME_LIMITS` 720, `CAPACITY_LIMITS` 656 (`.data.rel.ro`, 72 bytes a row) |
  | the runtime limits' door | 2,010 | `zext_runtime_limits_document` |
  | the owned address | about 1,800 | `parse_owned_address` 1,082, `core::fmt::write` 424, `AddressText` 288 |
  | other doors and reach | about 3,800 | `z_scout` +850, `z_config_default` +806, `LimitSet::is_empty` 501, `zext_config_document` 301, `process_limits::snapshot::state` 263, ... |

- **Steps, each with its expected Linux delta.**
  - **CD1, one resolution written in place.** The open, the doors and the runtime limits' door
    resolve a document as `resolve_under_into` resolves the doors' statements: the profile, the
    document's statements, the caller's, then the limits, each written where its snapshot lies,
    the first refusal answered. No `Resolved` record of origins and no `Refusals` are made, so
    `compose_document`, `compose` and `compose_limits` leave the library (the record stays the
    tests' and the zenoh-c ABI's). About -5 KB.
  - **CD2, the limits' rows without pointers.** A row of a limit's table holds its id as an
    offset and a length into one string of the ids, its capacity and its word in the integers they
    fit, so the tables are `.rodata` of about 16 bytes a row and need no relocation (on Windows
    each pointer of `.rdata` carries a base relocation too). About -4.5 KB.
  - **CD3, one reader of a member.** `read` and `read_limits` read the `zext` member and its
    `limits` member through one walk of a member's statements, which the runtime limits' door
    shares. About -4 KB.
  - **CD4, the owned address without `core::fmt`.** About -0.8 KB.
  - Together about -14 KB: about 35.5 KB, which is not the target.
- **Read after CD1 (`08609fde90`).** 46,636 over config-policy, whose own library fell 352 to
  22,104 because the doors and the open compose through one body (`compose_into`) instead of a
  copy in each; the library with both doors fell 3,560, against the -5 KB expected. The record's
  `compose_document` 3,946, `compose` 2,233 and `compose_snapshots` 1,230 left. What came:
  `write_limits` 1,683, the walk of a layer's limit statements once for every layer,
  `select_found` 788, no longer inlined into the record's walk, `resolve_layers_into` 660, and
  the runtime limits' door +1,029, whose check that a document states nothing now takes
  `LimitSet::is_empty` (501, a test of each of the session's limits) inline. Both walks read the
  tables CD2 packs.
- **Read after CD2 (`ab4697900f`, `9c2ae1ec7e`).** 40,884 over config-policy (config-policy's
  own library unchanged). A limit's row keeps the domain's integers, the capacity, the word's
  index and every yes-or-no in 48 bytes instead of 72 (`.data.rel.ro` -1,944); its id is still
  a pointer, because the tables are generated (`scripts/lib/wz_config.py`) and an id held as an
  offset into one string of a table's ids is the generator's to emit, which this lane does not
  run. A set of limits (`LimitSet`) keeps a bit for each limit stated and one for each
  `unbounded`, and a word for each number, instead of an `Option` of a value for each: a set
  that states nothing is all zeros, so making one (inlined into `z_scout`, `z_config_default`
  and the document's reader, -875, -734 and -837) and asking whether one states anything
  (`LimitSet::is_empty` 501, and -868 where the runtime limits' door took it inline) left.
  Together -3,760 of the row's 44,644 after the rows.
- **Read after CD3 (`62c355d2a5`, `71eb8d309f`).** 36,152 at the last of the steps below, the
  row read on each over config-policy's library of the same commit (22,104 throughout).
  - CD3, 38,096: a name, id or value of the document is decoded once into room of its own
    (`KnownText`, one body) and matched as bytes, instead of decoded again for each id it is
    compared with (`Json5Str::eq_str`); the members of `zext` are told apart by one `match` on
    the decoded bytes. The reader of the document was already the one the runtime limits' door
    reads with, so no second reader was there to share.
  - CD2's ids (`8f69cc9708` generator, `ef9db008e2` generated, `7072de2b52`), 36,984: each
    snapshot's ids are a generated constant, joined into one text when the build is compiled
    (`LimitIds`); a row holds where its id lies in it and how long it is, so a row is 32 bytes of
    `.rodata` and holds no pointer (`.data.rel.ro` -3,888, `.rodata` +2,392, the one body that
    reads an id +163). On Windows each of the 81 pointers was a base relocation as well.
  - CD4 (`8ac969a1cc`), 36,472: the owned address is read as four decimal octets, by the rules
    of `core::net::Ipv4Addr`, which a test holds it to; `parse_owned_address` 1,082 to 574, and
    the formatting writer CD3 already removed with `AddressText`.
- **The rest, a choice for the main session.** About 15.5 KB more comes only from the two parts no
  step above touches: the open's walk of a plan (7.35 KB) and the lexer (6.9 KB). Either (a) a
  config whose document states a limit opens in a region the build laid out at the limit's
  ceiling, its tables then lent no further than the stated counts, so no plan is walked at the
  open (a host's pages a session does not use are never resident; an image's allocator would hold
  the ceiling's bytes), or (b) the walk at the open and the lexer stay, and the budget is read
  again against them. Neither is taken by this lane without that decision.
- **Decided: (c), every open of a build that reads limits walks its plan.** A build with
  `config-limits` or `config-document` lays out the rows of every session from its config at the
  open (`PlanFrom::Config`, over `NoRegions`, a set of no region), so one input makes one plan by
  one path. The open by a region beside it (`PlanFrom::RegionsElseConfig`) is removed, and the
  build carries no region: no `PRESET_REGIONS`, no admission of a config by a region
  (`RegionSet::admitted`) and no open by one (`by_region`). (a) is not taken: a limit stated
  lower would no longer make the arena smaller. (b) is not taken: it keeps both paths linked. A
  build that reads no limit opens by its regions as before.
  - **Accepted when** (1) a session of the preset's config of each shape the build opens, under
    the opening limits and policy, reserves the plan, the bytes and the refusal of the region the
    build laid out for that shape, byte for byte, which a test holds; (2) the CPU the open's walk
    takes is measured and written here; (3) `PRESET_REGIONS`, `admitted` and `by_region` are gone
    from the library's symbols. A config that dials fewer endpoints than the region holds rows for
    (the region holds `MAX_STATIC_CONNECT`, 8) now reserves the rows of its own dials, fewer bytes
    than the region did: the plan is its config's.
  - **Expected.** About -5 KB: `PRESET_REGIONS` 3,160 (`.rodata`), `admitted::<Counted>` 1,665
    and the open's branch between the two paths.
  - **Read (`abac547319`, on `cfb52e6f13`).** 30,888 over config-policy, against 36,152 at
    `71eb8d309f`; config-policy's library, which opens by its regions, grew 9,176 with the work
    merged under it, which moved neither side of the row apart. Body by body the row moved
    -5,224, all of it this step's: `PRESET_REGIONS` -3,160, `admitted::<Counted>` -1,665,
    `assemble` -404 over `NoRegions`, `from_config` -83. (3) holds: no `PRESET_REGIONS`, no
    `RegionSet` body, and no line of `by_region` or of an admission in `assemble`'s code.
  - **(1)** is held by `wz-capi-coop`'s `the_walk_of_a_config_lays_out_the_region_of_its_shape`
    (the walk and the region of a client of 1 and of 8 dials, a listener that dials and one that
    does not, on `udp/` too, and a config past the build's faces: one plan, its bytes and its
    places, or one refusal) and `wz-capi-pico`'s
    `a_listener_of_the_preset_reserves_the_arena_of_its_region` (a real open of the preset's
    listener reserves its region's bytes, in a build of either kind).
  - **(2), the CPU** (`a8d9826974`, `the_walk_of_an_open_measured`, opt-level 3 with debug
    assertions, an i9-14900HX): the walk takes 229 ns for a client and 249 ns for a listener,
    where the admission by a region took 22 ns; an open pays about 0.2 us more, once, before its
    first dial.
- **The lexer (`67083221c3`).** 28,344 over config-policy (-2,544). The skip of a value walks an
  object and an array in one loop, an object's members read by name, each refusal still naming
  its container; and each scan a walk runs at several places (`skip_trivia`, `keyword`,
  `member_name`, `number`) is one body the walks call. Body by body: `skip_value` -1,410,
  `DocumentRows::read` -831, `next_member` -495, `keyword` +186 (now a body of its own). A
  string's text handed on between its escapes as one piece instead of a character at a time was
  measured and not kept: `walk_string_body` +85, +166 with the run found by `position`.
- **CD5, one table walks the whole document.** The members of `zext` and `scouting/gossip` are
  names of `config_members`' table, each read into the rows by its form (`RowsForm`), so one
  walker reads the document and refuses a member stated twice or a name it does not hold by one
  rule; the write and the doors stay. The reader's lasting owner is U12, a reader and printer
  generated from the document's typed description (`docs/zenoh-logic-as-sce-kinds.md`).
- **Confirmation.** Linux: section 5's reading, the door's library less config-policy's, after
  each step; Windows: the row, read by the main session on the tip of the last step.

### 3.4 time-base (Linux 15,776; budget 5,000 / 5,000)

- **Cause.** The session's clock becomes `SessionClock { Host, Program(TimeBaseHold) }`
  (`wz-capi-pico/src/time_base.rs`), so every generic body over the clock is instantiated for it:
  most are the same size renamed (`GroupPlace::step`, `window_hellos`, `lend_face_rows`), but each
  read is a match and each holder clones and drops an `Arc` arm (`pump` +1,553, `group_turn`
  +1,438, `pump_turn` +822, `look` +382, `walk_kept` +337, `drive_link` +337, ...: 6,856 in the
  engine); the scout's `hold_table` +1,099; `TimeBaseHold`'s drop 1,000 and `reserve` 391; the
  doors (`zext_time_base_advanced` 1,193, `zext_time_base_new` 712).
- **Fix (TB1, TB2).** The clock one concrete type in a build with the door: a `(context, now)` pair
  whose host form reads the host's clock, so no enum arm is cloned, dropped or matched in the
  engine's bodies; the program's word through one slot of the time base's room.
- **Expected.** Linux about 7 to 8 KB after TB1 and TB2; the doors and the hold are the rest.
- **Confirmation.** Linux: the engine's bodies the same size with and without the door; Windows: the
  row.
- **Read after TB1.** 15,776 to 7,072. The clock is a copy (`Host` or `Program(TimeBaseRef)`),
  read through one out-of-line `now_us` (272); the session's hold of its time base is the room its
  word is watched from, which the engine keeps for as long as it runs. Every generic body of the
  engine is now the base build's size renamed. What remains is the time base's own code: the
  doors (`zext_time_base_advanced` 1,193, `zext_time_base_new` 712, `zext_config_time_base` 87),
  the last hold's drop (`TimeBaseHold::drop` 1,000, its wake batch's initialisation 216 of it),
  `reserve` 391, the word's watch (344, `MoveWatch::drop` 235, `WakeBatch` drop 310) and
  `PicoSessionExt::new` out of line (560). TB2 as written (the word through one slot of a room)
  is how the code already was. 5,000 needs about 2.1 KB more from the time base's own wake paths.

#### 3.4.1 Acceptance: one wake path over a batch of unwritten slots, and a pool that is a list

- **Read on `0fce5e4029`.** 6,662. The word (`zext_time_base_advanced` 1,207) and the last
  hold's drop (`TimeBaseHold::drop` 1,014) each inline the same take-and-wake loop with a batch of
  its own: the batch's sixteen `None`s written (207 and 216 by line), each push dropping the slot
  it fills (104 and 89), and the batch's drop (310) a walk of sixteen slots that finds none, since
  each loop wakes all it keeps. The pool of time bases is a `Vec` reserved ahead of each return,
  so its growth paths (`grow_one` 102, the reserve in `zext_time_base_new`) are linked for a push
  that never grows.
- **Design.**
  - The batch is the fixed vector of the textbook: sixteen unwritten slots and a length. A push
    writes the next slot, the wake reads each written slot once, and nothing is written at the
    batch's making.
  - One out-of-line loop (`TimeBase::wake`) takes from the tables under their lock and wakes
    after it, for the word (the waits due and every watch) and for the retirement (all): the two
    callers name what is taken.
  - The pool is a list threaded through the time bases: each holds the link to the next free
    one, written under the pool's lock, so a return takes no memory by its shape, not by a
    reservation made when the time base was.
- **Behaviour held.** The time base's tests unchanged (a word wakes more than one batch, each
  once; waits end earliest first; the last holds go back to the pool with no memory taken), and
  new: a batch dropped before its wake lets its wakers go; a time base given back is the next one
  taken.
- **Expected.** About 900 from the batch and the one loop, about 250 from the pool: 6,662 to
  about 5,500.
- **Confirmation.** Linux: the row, and the word's and the drop's bodies by line.
- **Read after.** 6,662 to 5,318 on `7d5b11dd69`: the one loop (`TimeBase::wake`) is 967, the word's
  door 271 and the last hold's drop 215; the pool's growth paths are gone. What remains is the
  session's watch (`TimeBaseMoves::watch` 344 with its drop 99, `MoveWatch::drop` 242, the
  room's push and growth 93 and part of 162), the open's room and clock (`z_open` +772,
  `assemble` +284), `zext_time_base_new` 694 and the clock's read (`now_us` 272).
- **Then, the read and the retirement.** The program's time read through one out-of-line body
  (`TimeBase::now_ns` 239, shared by the clock and the word, which each inlined it): 5,126 on
  `b043765b6f`. The retirement wakes through the word's own take at the end of time (every wait
  due, every watch woken once more) and lets the watches' table go whole after the lock, so the
  loop has one take and no second mode: `TimeBase::wake` 967 to 592, the last hold's drop 215
  to 332; 4,838 on `66f0d09d2f`, under the 5,000 with about 160 to spare on Linux.
- **Measured and not taken.** A watch of a room placed at the open with no waker and given its
  waker in place (`MoveWatch::wake_with`): the engine's watch went from 344 to 155, but the
  room's watch came out of line (197) and the watch's drop folded into the session's word's
  (+240), 48 more in all; reset.

### 3.5 remote-declaration-watch (Linux 10,784; budget 7,000 / 7,000)

- **Cause.** `CoopEngine::hand_out` becomes a body of its own of 5,454 bytes (in the base build it
  is inlined into `deliver`'s closure, 1,816 less), most of it the telling of each watch
  (`wz-capi-coop/src/engine/told.rs`, 1,225 bytes by line) and the face plane's walk inlined into
  it; `zext_decl_watch_declare` 1,834 (the engine's declare inlined into its one door) and
  `zext_decl_watch_drop` 994.
- **Fix.** The telling as one out-of-line body that `hand_out` calls when a watch is owed, so the
  delivery is the base build's plus one call; the door's declare and drop through the engine's
  entity path, as the other entities' doors.
- **Expected.** Linux about 6 to 7 KB; Windows x64 under 7,000 needs the ratio of today (1.44, the
  most of the nine: many small bodies) read again on the commit.
- **Confirmation.** Linux: `hand_out` and `deliver` the base build's size plus the call; Windows:
  the row.

- **Attribution read again.** `hand_out` is not the watch's: it is the face plane's telling
  (`told.rs` 1,225, `face_plane.rs` 654), the same bytes the base build inlines into
  `deliver`'s closure, put out of line once the watch's delivery calls it a second time. The
  watch's own bytes are its delivery inlined into that closure (`decl_watch.rs` 1,285 of it, with
  `next_call`, the copy of each event's key and the walk of the peers' tables for a catch-up:
  about 3.6 KB in all), the declare door with the observers it installs (1,834), the drop door
  (994), the close's return of the sinks (+880), the table's sizing (`under` 655), the observer
  (`heard` 442), the dispatch's hold of an event (+386) and the program's sink (373). No body
  holds the 3.8 KB to 7,000 (5.9 KB at today's Windows ratio): the watch is a plane of its own
  beside the session's entities, with its own rows, room, copy of events and catch-up walk. The
  structural step is the watch as an entity of the session's tables whose events go through the
  delivery every other entity's do; it is a design of its own, written below.

#### 3.5.1 Acceptance: the watch as an entity of the session, in the one-lock direct form

The round form goes (D6.5b): a session's records are handed out as they are read, under the one
lock of the session, and a call is made after the lock with the callback taken out of its row,
as the matching listeners' are (`CoopEngine::owed_matching`). The watch is written for that form
alone.

- **Target.** Linux at most 4,850 over host-peer. The Windows rows of int-dll-1202 read 1.443
  (x64, 15,560) and 1.309 (x86, 14,116) of the Linux 10,784, the most of the nine, because the
  watch is many small bodies, each with its unwind data: 4,850 is about 7,000 on x64 and about
  6,350 on x86. Fewer bodies lower the ratio; it is read again on the commit.
- **Design.**
  - A watch is a row of the session's tables (`SessionTables`), declared and undeclared through
    the entity path the doors of the other entities take (`Kind::DeclWatch`), so
    `zext_decl_watch_declare` and `zext_decl_watch_drop` are the entity doors' shape (a kind,
    a sink, a place) and no table of its own (`DeclWatches`, `Table`, `Row`, `Cell`) is
    linked.
  - The events a row is owed lie in the row: a small ring of the events of one message (two: a
    declaration or retraction and the end of the initial declarations) and a count of those lost,
    written under the session's lock by the observers as the dispatch applies a `Declare`.
  - The delivery after a read takes the first row owed an event, its sink out of the row, under
    the lock, and calls it after the lock: one walk shared with the matching listeners, generic
    over the row, so the delivery's growth is a call and a row type, not a second walk.
  - The catch-up of a new watch is the same delivery reading the peers' tables a declaration a
    call, as now; the copy of the key into a room of the watches' own goes, the key read where
    the row's ring holds it.
- **Expected.** The doors about 1,000 (from 2,828), the observers about 600 (from 1,097), the
  delivery about 1,500 (from about 3,600 inlined in the delivery's closure), the catch-up about
  900, the sink 373: about 4,400.
- **Confirmation.** Linux, on the tip that removes the round form: no `DeclWatches` and no
  `decl_watch::Told` in the library, `hand_out` and the delivery the base build's size plus
  the shared walk's instance; the watch's tests (`engine::decl_watch`'s, the pico doors') pass
  unchanged; Windows: the row.

### 3.6 device-requires (Linux 9,960; budget 4,000 / 4,000)

- **Cause.** The door (`zext_config_device_requires` 2,078), its JSON writer
  (`DeviceRequires::to_json` 1,806, `push_words` 761, `Facilities::words` 602), the facilities'
  reading (`device_requires_of` 1,424), the open's reading given a second caller
  (`read_open` 1,005, `parse_group_locator` 1,965 and `parse_listen_locator` 458 now out of line,
  `open_group` -1,770), `GenericShunt::next` 669 (a `collect` of `Result`s) and `read_all` 486.
- **Fix.** The answer written by one writer over the facility bits (one pass, no word list built
  first); `read_all` without collecting into a `Vec` of `Result`s; the endpoint kinds read from the
  open's reading the door already calls, so no second parse of a locator is linked.
- **Expected.** Linux about 5 to 6 KB; a budget of 4,000 asks for the door, the facility bits and
  the writer alone, which is read again after this step.
- **Confirmation.** Linux: no `GenericShunt` and no second locator parser in the door's delta;
  Windows: the row.
- **Read again at `f6b3534813`.** 9,696: the door 1,904, `to_json` 1,806, `device_requires_of`
  1,424, `read_open` +986 against `open_request` -877 (the open's reading out of line, now that
  two callers share it), `push_words` 761, the `collect` of `Result`s 723, `Facilities::words` 602,
  `read_all` 486, `Vec` growth 330.
- **Accepted when** (1) the answer is read from the facilities' sets as the facts give them
  (`Requirement`), and the pico door writes its JSON from those sets in one pass, no list of
  words and no `Vec` of readings made, one writer of the JSON shared with the readers that list
  words (`DeviceRequires::to_json`); (2) the engine's own facilities are a constant set, not
  words matched against the vocabulary at each answer; (3) every answer is byte for byte the
  one `DeviceRequires::to_json` gave for the same facts, which a test holds over the cases of
  each kind of endpoint, a refused one and an unknown one; (4) the door reads each locator it
  names at most once, by the open's own reading. Expected about -3 KB.
- **Done.** `43c1d82592`: a `RequirementReader` takes each endpoint as its open read it and
  answers a `Requirement` of facility sets; `DeviceRequires` is built from it for the readers that
  list words, and one generic writer (`write_json`) writes both. The pico door hands its locators
  in one at a time: no `collect`, no `read_all`, no `ReadFacts`. 9,696 -> 6,312: the door with
  the reader inlined +394, `push_words` over the set 589, `push_json_string` copying runs between
  escapes 887; gone `to_json` -1,806, `device_requires_of` -1,424, `push_words` over a list -761,
  the `collect` -723, `Facilities::words` -602, `read_all` -486. Merged with `a10a47c394`
  (`6677d2b8e9`): 5,776, the door 3,019 with every step inlined, `push_words` 589, `read_open`
  +158 net of `open_request`; no `GenericShunt` and no locator parser in the delta.

#### 3.6.1 Acceptance: one reading of an endpoint, and the refusals' one opening

- **Read on `66f0d09d2f`.** 5,776 (text 3,936, `.rodata` 1,664, `.data.rel.ro` 176). The door
  is 3,019 with every step inlined: the reading of an endpoint (`read`, with the engine's
  refusal of it, `refused_reading`) is inlined at each of its three callers (the group, the
  listener, each dial), so its match on the role and its refusal's reasons are linked three
  times. Of `.rodata`, about 1,600 is the refusals' reasons, and twenty of them open with the
  same thirty-one bytes ("the open refuses this config: ").
- **Design.**
  - The reading of one endpoint is one out-of-line body that the three callers call with the
    role, so the door links it once.
  - A refusal names what refused, and the door writes the reason as the one opening followed by
    that: the opening is written once in the library, not once per reason.
- **Behaviour held.** Every answer byte for byte as before: the door's tests of each refusal's
  code and reason and of each kind of endpoint (`device_requires::`), unchanged.
- **Expected.** About 400 from the one reading and about 550 from the opening: 5,776 to about
  4,800. 4,000 on Windows x64 (1.14 of Linux on `int-dll-1202`) is about 3,500 on Linux, read
  again after this step.
- **Confirmation.** Linux: one body of the reading in the door's delta; the row.
- **Read after.** The opening taken: 5,776 to 5,384 on `6f0d6bcb47` (`.rodata` 1,664 to 1,240,
  the door's text about as before). The one reading measured and not taken: out of line (725) it
  left the door cheaper to inline into, and the JSON writer folded into the door while
  `push_json_string` came out of line (887): 8,121 with it, so the reading stays inlined. The
  ways of writing the opening differ by up to 290 bytes by how the allocator's growth is linked
  (`String::from` 5,640, `String::new` 5,672, `concat` 5,384); `concat` is kept. What remains:
  the door 2,960 with its steps inlined, the open's reading +158 net, the facility words 589,
  `listened_endpoint` 237, the reasons and the vocabulary in `.rodata` 1,240. 4,000 on x64 asks
  for about 1,900 more on Linux, which no body holds; read again with the Windows row.

- **Read on `bf8f90e4f8`.** A dial is read under the session's `dial-address-reader` policy,
  and the door's reading of an endpoint is out of line since: 8,073. What an endpoint needs is one
  body the binds and the dials call (`0e30adb829`): 7,633; a JSON string's escape is one piece
  from one table (`4487456a63`): 7,601, its text 224 less and the table 192 more.

### 3.7 switch-doors (Linux 8,464; budget 9,086 / 11,357)

- **Cause.** Eight doors `zext_*_on_links` of about 190 bytes each, `declare_on` 1,811 beside
  `declare_entity`, `get_on` +1,211, the dispatch's reach of a link set (`slot_observer` +1,120).
  Linux is under the budget; Windows is over by 2,318 (x64) and 1,455 (x86): the eight doors and
  their `.pdata` and `.xdata` each.
- **Fix.** The eight doors as one body over the entity kind that each exported name calls with its
  kind (the door's checks once), so the per-door bytes are a call.
- **Expected.** Linux about 7 KB; Windows x64 about 9 KB.
- **Confirmation.** Windows: the row, at both widths.
- **Read again at `6677d2b8e9`.** 8,888: the doors 1,820 (`zext_declare_querier_on_links` 441 with
  the querier's declaration inlined, `zext_get_on_links` 250, the other six 171 to 203, each with
  the set's admission inlined: the mask walked slot by slot into a set again, the session read,
  the policy asked); the engine's declaration on a set (`declare_on` +273 over `declare_entity`,
  `get_on` 916, `declare_row` 371, `put_on_faces` 344, `declare_filtered` 324); the pico bodies
  that take a set (`declare_entity` +149, `declare_querier_at` +119, `declare_publisher_with` +89).
- **Accepted when** (1) a door's checks are one body out of line (`admitted_on`), which every
  `*_on_links` door calls once, so a door is that call and its body's; (2) a set's value is read
  as the mask it is (`LinkRestriction::of_mask`), not walked slot by slot and gathered again;
  (3) the refusals keep their order and codes (no slot `Z_ERR_INVALID` before the session, a
  missing session `Z_ERR_NULL`, the policy off `ZEXT_ERR_POLICY_OFF`), which the door tests hold;
  (4) Linux: each of the six declaring doors under 100 bytes. Expected about -1 KB on Linux; the
  Windows row, read by the main session at both widths, loses each door's inlined admission and
  the `.pdata` and `.xdata` that its larger frame needed.
- **Done (admission).** `43f4235d03`: 8,888 -> 8,136 (-752). `admitted_on` is one body of 129
  bytes; the doors lost 87 to 179 each: subscriber, queryable and liveliness subscriber 94, token
  80, put 84, publisher 112, get 119, querier 262. (1) to (3) hold. (4) holds for four of the six
  declaring doors: the publisher's and the querier's each inline the prologue of the body only
  that door calls (`declare_publisher_on`, `declare_querier_on`), a null check and the nulling of
  their block, so no byte of it is a copy. Folding those two bodies into the entity door's one
  body (`door::declare_on`, with `DeclareInto` and the querier's kind handed the door's set) is the
  next step of this cell; it changes the declaration rows of other files and is left for a
  decision of the main session.
- **Done (one door body).** Decided by the main session: every door that declares an entity on
  a set goes through `door::declare_on`. `a51c63469a`: `DeclareInto` is handed the door's set,
  the publisher's kind passes it to its write filter and the querier's kind is one that writes
  its place (`declare_querier_into`, which refuses a refused set once its encoding is let go of);
  `declare_publisher_on`, `declare_querier_on` and the querier's row of places are gone. 8,136 ->
  8,088 (-48 on Linux, the two prologues having had one caller each); the publisher's and the
  querier's doors 89 bytes each, so (4) holds for all six declaring doors. The Windows row, two
  exported doors with smaller frames, is the main session's to read.

- **Read on the final form (`bf8f90e4f8`).** The zext doors' final form states a set in each
  door's options (`links_on`, `stated_on`) and has no door of its own for a set, so the one
  door body for a set (`a51c63469a`) went with the doors it served: 10,168. The admission is one
  body again, its mask read whole (`a8ac44195b`): 9,704.
- **Read on the final form, the door bodies.** A door's options are read by one body out of line
  (`9d8e321c1b`; the six option structs share one layout, so their reads are one function): 9,352,
  each declaring door 78 bytes less. Every door that declares on a set goes through one body again
  (`ec913db63e`): the upstream doors call it with no set, so `declare_entity` is inlined in it once
  (`declare_on` 738, `declare` a forwarding call, `declare_entity` -696); the querier's kind writes
  its handle and is handed the set (`declare_querier_into`, `declare_querier_at` inlined in it,
  `zext_declare_querier` -173): 9,032, the base 16 bytes less. What is left: the cooperative
  engine's part, 4,938 (not this lane's), and the three doors that read options of their own
  (`zext_put` 333, `zext_declare_publisher` 309, `zext_get` 287).

### 3.8 e2e-supervision (Linux 6,208; budget 8,000 / 8,000)

- **Cause.** Fourteen doors and four interface doors, most of 60 to 120 bytes; on Windows each body
  carries its unwind data, so the row reads 8,836 (x64) and 9,568 (x86) where Linux reads 6,208.
  `poll_state` 1,071, `zext_stream_supervisor_new` 717, `start_task` 620 with its thread body 370.
- **Fix.** The small accessors of the supervisor's state through one body (as 3.7); then read again.
- **Expected.** Windows x64 and x86 under 8,000, by about 1 to 2 KB.
- **Confirmation.** Windows: the row, at both widths.
- **Read again at `6677d2b8e9`.** 6,129: `poll_state` 1,037, `zext_stream_supervisor_new` 722,
  `start_task` 626 and its thread body 370, `set_sender_present` 601, `received` 540, `add` 391
  (each with the supervisor's step of one caller inlined), `stop_task` 243, `drop` 168, the
  interface doors 31 to 119, and seven doors of 43 to 104 that each take the handle, the lock and
  the refusal of a null supervisor for one read or write (`stream_errors`, `set_callback`,
  `node_errors`, `set_condition`, `notify`, `phase`, `poll`).
- **Accepted when** (1) every door that reads or writes a supervisor's state is one body out of
  line (`ask`) handed what the door asks (`Ask`): the handle read, the null supervisor and the
  gravestone refused, the lock taken, once, and a door is the checks of its own arguments, that
  call and the writing of its answer; (2) the door's poll and the task's are one function over the
  locked state; (3) every code and its order is kept, which the door tests hold, with a test that
  every door answers a null supervisor and the gravestone as its header says; (4) Linux: each of
  the seven small doors under 40 bytes. Expected about -300 on Linux; the Windows rows, read by the
  main session, lose the lock and the handle's reading of each door and its frame.
- **Measured and not taken.** The one body was written (`Ask`, `ask` out of line, `poll_locked`
  shared by the door and the task) and read on Linux: 6,129 -> 6,329 (+200). `ask` was 1,352
  against the 1,295 the three large doors gave up and about 100 the seven small ones did; each
  door kept a call, an `Ask` built in memory and its answer's mapping (42 to 79 bytes, so (4) is not
  met), the match added a jump table, and the clock's reading went out of line (+117). The
  handle's reading and the lock were about 20 to 50 bytes a door, less than the dispatch that
  replaces them. Not landed; the test that every door answers no supervisor as its header says
  (`ad3b378fe8`) is kept. The Windows excess (8,836 x64 and 9,568 x86 over 6,208, the x86 the
  larger) is not unwind data alone, which x86 does not carry; the next step needs the Windows
  rows by symbol, from the main session, before a structure is chosen for it.

### 3.9 app-transport (Linux 84,152; budget 24,000 / 23,000)

- **Cause A, the second instance of each link driver.** The program's sockets are types of their
  own, so the stream and datagram drivers, the group's link driver and the dial are compiled a
  second time for them (`wz_runtime_coop::stream_link` 6,641, `udp_link` 3,215,
  `wz_session_mcu::group_drive` 1,637, `dial` 1,689, `faces` 2,466, the drop glue of each,
  `core::ptr` 3,365): about 19 KB.
- **Cause B, the table's calls through a closure each.** `AppTransport::with` hands each table
  method to `TableLock::lock_with` as a `&mut dyn FnMut`, so each of its 40 call sites is a closure
  body, a vtable and a `call_once` shim (`core::ops` 4,257 and `.data.rel.ro` 4,248).
- **Cause C, the feature's own code.** The table (`wz_session_core::app_link_table` 13,355), the
  transport (`app_transport` 10,963 with the closures), the links over it
  (`wz_runtime_coop::app_link` 10,154), the address text read by `core::net`'s parser (2,035) where
  the host's links use the host's `inet_pton`.
- **Cause D, the second stack around the engine.** `EitherLinks` (`either_links.rs`): the engine's
  bodies renamed and a match at each call into the links: `engine` +1,744, `transport` +1,348,
  `either_links` 624. Smaller than `arch-win-ext.md` section 7.1 assumed.
- **Fix A (AT1).** The program's sockets one kind of the host's sockets: the drivers instantiated
  once over a socket that is the host's or the program's, the difference a match inside the socket's
  few calls.
- **Fix B.** The table's lock taken and let go around a direct call (a guard), not a closure handed
  through `dyn`.
- **Fix C.** The address read by the reader the host links already use; the table's and the
  links' waits through the runtime's link waits (AT3).
- **Expected of A to C alone.** About -26 KB: Linux about 58 KB. That is not 24 KB, so the door is
  redesigned rather than trimmed: section 3.10.
- **Confirmation.** Linux: one `StreamDriver` and one `UdpDriver` body each in the door's library,
  no `call_once` shims of `with`; Windows: the row.

### 3.10 app-transport redesigned: one driver set, the program's transport behind one seam

The cause the readings name is a shape, not a body: the program's transport is built as a second
network stack (`EitherLinks<HostLinks, AppLinks>`) with sockets, listeners, waits and a remainder
of its own, so every link driver the host's stack has is compiled again for it, and the table the
program's calls go through is reached by a closure per call. The design takes the stack away and
keeps the transport as what it is to a driver: a socket.

- **R1, one socket seam.** In a build with the door, the host stack's stream and datagram socket
  types are each an enum of the host's socket and the program's (`HostOrProgram<S, P>`), each of
  the socket trait's few calls (`try_read`, `try_write`, `wait_readable`, `wait_writable`,
  `close`) one match. The stack (`IpLinks`) dials, listens and joins by the locator's owner
  (`kind_for_locator`, as the table reads it now), so `StreamDriver`, `UdpDriver`,
  `GroupLinkDriver`, the dial and the faces are compiled once, and `EitherLinks`, `JoinedWaits`,
  `EitherGroup`, `EitherDial` and their engine instance are gone. A build without the door names
  the host's socket types as today: its bodies do not change.
- **R2, the program's waits are the stack's.** A program event (`zext_transport_received`,
  `_event`, `_accepted`) wakes the waker the stack's idle wait registered, as a socket's
  readiness does (`JoinedWaits`, `wake_beside`). `app_link`'s own wait of one link (`wait_parked`)
  stays: it is the program's links' counterpart of the kernel's poll of one descriptor, and the
  session's wake has one consumer, so a sender waiting for room cannot park on it. Taking it away
  changes the ABI's contract (the program handing a blocking wait), outside this door's steps;
  every wait of a link is one body over it (`until`).
- **R3, the table under a guard.** `TableLock` hands a guard that lets the lock go when dropped,
  and `AppTransport::with` is a call between the two; each table method is one body called
  directly. No closure is handed through `dyn`, so the 40 closure bodies, vtables and shims and the
  second copy of a method inlined into two closures (`receive` and `take`, 1,611 each) go.
- **R4, bytes once.** What the program hands in is copied once into the link's receive ring and
  lent to the driver's read as a host socket's kernel bytes are; a send the program took in part
  leaves its rest to the driver's own owed bytes (`tx-stream-owed`), so the table holds no
  `Remainder` and `send_answered` no rest. An address is read by the reader the host's links use
  (`locator_text`), not `core::net`'s parser.
- **R5, one machine.** The link's states and what each program event does are the compiled app-link
  machine's (`wz_session_core::app_link`, `AppLinkCompiled::process_event`, 191 bytes today, which
  the table's own methods decide around); the table keeps the rows (handle, kind, receive ring,
  waker, the drive thread's due calls) and hands each event to the machine.
- **R6, one region set.** With one stack a session over the program's links has the host's rows,
  so `PRESET_APP_REGIONS` (3,160 bytes of `.rodata`) is the host's set.

The bytes, Linux (`.text`, `.rodata`, `.data.rel.ro`), from the reading at `bbee609a95`:

| part | now | after | step |
|---|---:|---:|---|
| drivers, dial, faces and engine compiled again, `Either*` (`stream_link` 6,641, `udp_link` 3,215, `group_drive` 1,637, `dial` 1,689, `faces` 2,466, drop glue 3,365, `engine` 1,744, `transport` 1,348, `either_links` 624, the session core's link bodies 2,696) | 25,425 | 2,000 (the socket matches) | R1 |
| the program's waits and sockets (`app_link`) | 10,154 | 3,500 (socket calls, the listeners' accept) | R1, R2 |
| the table's calls by closure (`core::ops` shims 4,257, vtables 4,248, a method inlined twice 1,611) | 10,116 | 0 | R3 |
| the table and the transport's own logic (`app_link_table` 13,355, the rest of `app_transport` 9,352) | 22,707 | 9,000 | R4, R5 |
| address text (`core::net` 2,035, `core::str` 709) | 2,744 | 0 | R4 |
| the app regions | 3,160 | 0 | R6 |
| doors, the session's glue, `.rodata` rest | 9,846 | 5,000 | R3 (the doors call the table directly) |
| **total** | **84,152** | **19,500** | |

19,500 on Linux is about 20,100 on x64 by today's ratio (1.03) and about 19,000 on x86 (0.97),
under 24,000 and 23,000 with a margin of about a sixth. The figure that carries the most doubt is
the table's 9,000 after R5: it is the budget's own allowance (`arch-win-ext.md` 7.2), and the
machine's decisions are read from the table's methods before R5 is written; R1 to R4 and R6 are
read alone first (expected about 62 KB taken), so the margin is known before R5.

Order: R3 (self-contained, `wz-session-core`), the program's sockets placed as the host stack's
own so the drivers are built once (R1's first half), R2, R4, R6, then R5. R1's second half, the
program's links one kind inside `IpLinks` with no `EitherLinks`, is measured again after R2: a
session over the program's transport alone builds no host stack today (no socket, no TLS material
read), which one kind inside `IpLinks` would make it build, against a glue of about 4 to 6 KB,
3.3 KB of it the dispatch of the two stacks' waits, which R2 keeps. Behaviour held by the app transport's door tests
(`wz-capi-pico` `app_transport_doors`), `wz-runtime-coop`'s app link tests, the table's tests and
the formal model's traces (`docs/formal/app-transport`).

- **Read after R3 and AT1 (`22c7b1f2c2`, `56583e681f`).** The all-doors DLL (x64, `ship`) -26,532
  and -18,252. AT3's four waits are one body in AT1 (`until` over `wait_parked`): their bodies
  11,292 to 8,316 (-2,976), within AT1's -18,252.
- **R1's second half, read again after R2 (`edd7412c6f`, the x64 all-doors DLL).** The two stacks'
  glue is 4,718 bytes of bodies of their own: the waits' dispatch 3,729 (`EitherWaits` `wait` 956,
  `clone` 423, `wake` 396, `wait_ready` 270, `hold_links` 68; `BothWaits::wait_sorted` 971;
  `EitherLinks::waits` 645) and the dial, the ports, the rows and the queues 989. Not taken: one
  kind inside `IpLinks` would make a session over the program's transport alone build the host's
  stack, and a session over both (`link-settings`) still dispatches its waits between the two.
  Next is R4.
- **R2b, the waits' dispatch one body (`ef84dcb1e2`).** `EitherWaits`, `BothWaits` and
  `EitherWake` are one `JoinedWaits`: the system's waits and, where the session holds the
  program's transport, the program's side beside them. A session over the system's sockets alone
  waits on them as they are after one look at a side it does not hold; one over the program's
  transport alone parks on system waits that hold no socket and on their wake, not a look a
  millisecond long.
- **R2b's park of a session over the program's transport alone, undone.** That park was a wait of
  the system's (a poll of an eventfd, a completion port made for the session) for a session that
  holds no handle of the system's: an OS resource no link uses, and a block the formal model's
  scheduler cannot see, so the model-run door test
  (`app_transport_doors::a_two_member_group_carries_a_put_and_a_get`) stopped. `JoinedWaits`
  stays one type and one impl, its state the system's alone, the program's alone or both
  (`link-settings`): one stack alone waits on its own waits as they are, with its own wake, and a
  build without `link-settings` holds no body of the two stacks' park.

## 4. Order

1. shared-key-ids A (a self-contained body), then time-base, remote-declaration-watch,
   config-policy A and B, device-requires, the door bodies of switch-doors and e2e-supervision, then
   app-transport A to C and config-document.
2. After each fix: the Linux delta of its door (section 5), recorded in section 6, and the commit
   named to the main session for its pc3-win reading.

## 5. The Linux reading

The build `--size-features` makes, on Linux: the C library's crate with host-peer's features as
`pico_windows_package.py` resolves them (`library_features`), with the door added, in the
`capi-nostd` profile and its configuration, with line tables for the attribution:

```
bx --local -- cargo build --manifest-path crates/Cargo.toml -p wz-capi-pico-lib \
    --profile capi-nostd --config crates/.cargo/capi-nostd.toml \
    --config 'profile.capi-nostd.debug="line-tables-only"' \
    --target x86_64-unknown-linux-gnu --no-default-features \
    --features abi/os-host,abi/link-udp,abi/scout,abi/peer,abi/multicast-transport,abi/query,\
abi/queryable,abi/liveliness,abi/liveliness-get,abi/advanced,abi/unstable-api,abi/connectivity,\
abi/multi-thread[,abi/DOOR]
```

The door's bytes are the sections' differences over its base (`host-peer`, or `host-peer` with
the doors it implies, section 2) (`size -A`: `.text`, every `.rodata*`,
`.data.rel.ro`); its bodies are `nm -S -C` of the two libraries with every generic argument below
the outermost folded, so a body renamed by a type the door brings pairs with its base twin and only
the bytes that changed remain. A body new to the door is placed by its line table
(`objdump -d -l`).

## 6. Linux readings, before and after

| door | before (`bbee609a95`) | after | commit |
|---|---:|---:|---|
| app-transport | 84,152 | | |
| config-policy | 42,512 | 22,456 (A, B); 22,104 (CD1); 23,552 (on `0fce5e4029`); 21,360 (profiles as sets); 20,480 (names in one text a row); 22,712 (on `5c72f84315`, 59 policies) | `5562a45eea`, `a52b7fef64`; `08609fde90`; `d40d2141da`; `2b925a65d5`, `7f88c273dc`; `5c72f84315` |
| config-document | 29,724 (over config-policy) | 49,844 (over config-policy after A); 46,636 (CD1); 40,884 (CD2); 36,152 (CD3, CD2's ids, CD4); 30,888 (one walk, on `cfb52e6f13`); 28,344 (the lexer) | `a52b7fef64`; `08609fde90`; `ab4697900f`, `9c2ae1ec7e`; `71eb8d309f`; `abac547319`; `67083221c3` |
| shared-key-ids | 25,040 | 18,000 (A); 17,520 (A, B) | `a1febb2838`; `169bf353cd` |
| time-base | 15,776 | 7,072 (TB1); 6,662 (on `0fce5e4029`); 5,318 (one wake loop, pool list); 5,126 (one read); 4,838 (one take); 4,822 (on `5c72f84315`) | `13ab09437c`; `7d5b11dd69`; `b043765b6f`; `66f0d09d2f`; `5c72f84315` |
| remote-declaration-watch | 10,784 | | |
| device-requires | 9,960 | 9,696 (on `f6b3534813`); 6,312 (one reader); 5,776 (merged with `a10a47c394`); 5,384 (one opening); 8,073 (on `bf8f90e4f8`, a dial read under the reader policy); 7,633 (needs in one body); 7,601 (escapes from one table) | `43c1d82592`; `6677d2b8e9`; `6f0d6bcb47`; `bf8f90e4f8`; `0e30adb829`; `4487456a63` |
| switch-doors | 8,464 | 8,888 (on `6677d2b8e9`); 8,136 (one admission); 8,088 (one door body); 10,168 (on `bf8f90e4f8`, the doors in their final form); 9,704 (one admission); 9,352 (one options read); 9,032 (one door body) | `43f4235d03`; `a51c63469a`; `bf8f90e4f8`; `a8ac44195b`; `9d8e321c1b`; `ec913db63e` |
| e2e-supervision | 6,208 | | |
