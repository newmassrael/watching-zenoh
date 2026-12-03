# Feature cells: the Windows doors over budget, attributed and closed

The release DLL is held, door by door, against the like-for-like library without that door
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
  by key), from `zext_config_key_ids` and from the document's `key-ids` member, at a door or an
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
  arena, so the walk is this door's; its cost is read again here: the arena's walk (6,473) and the
  engine's opens over a counted plan (6,827).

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
  round every other entity's do; it is a design of its own, not started here.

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

### 3.7 switch-doors (Linux 8,464; budget 9,086 / 11,357)

- **Cause.** Eight doors `zext_*_on_links` of about 190 bytes each, `declare_on` 1,811 beside
  `declare_entity`, `get_on` +1,211, the dispatch's reach of a link set (`slot_observer` +1,120).
  Linux is under the budget; Windows is over by 2,318 (x64) and 1,455 (x86): the eight doors and
  their `.pdata` and `.xdata` each.
- **Fix.** The eight doors as one body over the entity kind that each exported name calls with its
  kind (the door's checks once), so the per-door bytes are a call.
- **Expected.** Linux about 7 KB; Windows x64 about 9 KB.
- **Confirmation.** Windows: the row, at both widths.

### 3.8 e2e-supervision (Linux 6,208; budget 8,000 / 8,000)

- **Cause.** Fourteen doors and four interface doors, most of 60 to 120 bytes; on Windows each body
  carries its unwind data, so the row reads 8,836 (x64) and 9,568 (x86) where Linux reads 6,208.
  `poll_state` 1,071, `zext_stream_supervisor_new` 717, `start_task` 620 with its thread body 370.
- **Fix.** The small accessors of the supervisor's state through one body (as 3.7); then read again.
- **Expected.** Windows x64 and x86 under 8,000, by about 1 to 2 KB.
- **Confirmation.** Windows: the row, at both widths.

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
  `GroupLinkDriver`, the dial and the faces are compiled once, and `EitherLinks`, `EitherWaits`,
  `EitherGroup`, `EitherDial` and their engine instance are gone. A build without the door names
  the host's socket types as today: its bodies do not change.
- **R2, the program's waits are the stack's.** A program event (`zext_transport_received`,
  `_event`, `_accepted`) wakes the waker the stack's idle wait registered, as a socket's
  readiness does; `app_link`'s own waits (`wait_parked`, `OwnerWaits`, `Held::wait_*`, two
  waker vtables) are not built.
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

Order: R3 (self-contained, `wz-session-core`), R1 with R2 (`wz-runtime-coop`, `wz-capi-coop`,
`wz-capi-pico`), R4, R6, then R5. Behaviour held by the app transport's door tests
(`wz-capi-pico` `app_transport_doors`), `wz-runtime-coop`'s app link tests, the table's tests and
the formal model's traces (`docs/formal/app-transport`).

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
| config-policy | 42,512 | 22,456 (A, B) | `5562a45eea`, `a52b7fef64` |
| config-document | 29,724 (over config-policy) | 49,844 (over config-policy after A) | `a52b7fef64` |
| shared-key-ids | 25,040 | 18,000 (A); 17,520 (A, B) | `a1febb2838`; `169bf353cd` |
| time-base | 15,776 | 7,072 (TB1) | `13ab09437c` |
| remote-declaration-watch | 10,784 | | |
| device-requires | 9,960 | | |
| switch-doors | 8,464 | | |
| e2e-supervision | 6,208 | | |
