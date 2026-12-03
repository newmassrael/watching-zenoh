# SC: one scouting window

Lane SC. The size ledger of `pico-api-coop-nostd` at main `7e1cd6bf3e` reads the `scouting` job at
9,099 B against zenoh-pico's 3,197 B, and names no lane for it. This note reads zenoh-pico's scout
line by line, reads the window wz runs today and where its bytes lie, fixes the structure that
replaces it, the bytes each case is to reach and what is accepted, and lists the decisions the
lane needs before code. Every byte figure is **[measured]** (the explain report of that build,
function bytes by owner and by body) or **[estimate]**.

## 1. zenoh-pico 1.10.2: what a scout is

### 1.1 The flow, by source

`z_scout` (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_scout(z_moved_config_t *config`):
takes the closure's context, wraps the call in a heap `__z_hello_handler_wrapper_t`, reads
`what` from the options or the config with `strtol`, the group from
`Z_CONFIG_MULTICAST_LOCATOR_KEY`, the budget with `strtoul`, the zid with `_z_uuid_to_bytes`
(no refusal), calls `_z_scout`, frees the wrapper, drops the config and nulls the closure.

`_z_scout` (`src/net/primitives.c` @ `_z_hello_slist_t *hellos = _z_scout_inner(what, zid, locator, timeout, false);`):
runs the window, then drains the list from its head, calling the callback on each, then the
closure's drop. The list was built by prepending, so the last responder comes first.

`_z_scout_inner` (`src/session/scout.c` @ `_z_hello_slist_t *_z_scout_inner(`), the window:

| step | source (`src/session/scout.c` @) | what |
|---|---|---|
| tx buffer | `scout->_tx_buffer = _z_wbuf_make(SCOUT_BUFFER_SIZE, false);` | 32 B on the heap |
| rx buffer | `scout->_rx_buffer = _z_zbuf_make(Z_BATCH_UNICAST_SIZE);` | one unicast batch on the heap |
| links | `_z_udp_unicast_interface_iterator_next(&iter)` | one UDP link per interface, at most `Z_MAX_NUM_SCOUT_INTERFACES` (`_Z_WARN("Scouting link limit reached, ignoring interface: %s", iface_name);`); with `iface` stated, the one link |
| no link | `return _z_scout_links_size(&scout->_links) > 0 ? _Z_RES_OK : _Z_ERR_TRANSPORT_OPEN_FAILED;` | the scout ends with nothing |
| send | `return sent ? _Z_RES_OK : _Z_ERR_TRANSPORT_TX_FAILED;` | sent when at least one link sent |
| loop | `while (z_clock_elapsed_ms(&start) < timeout) {` | the budget is the window |
| wait | `if (_z_socket_wait_readable(&iter, Z_CONFIG_SOCKET_TIMEOUT) < _Z_RES_OK) {` | one wait over every link; a failed wait reads every link |
| read | `size_t len = _z_link_recv_zbuf(_z_scout_links_at(&scout->_links, link_id), &scout->_rx_buffer, NULL);` | one datagram per ready link per turn |
| decode | `_Z_RETURN_IF_ERR(_z_scouting_message_decode(&message, &scout->_rx_buffer));` | a datagram that does not decode is no answer |
| MID | `ret = _Z_ERR_MESSAGE_UNEXPECTED;` | anything but a Hello is no answer |
| record | `*hellos = _z_hello_slist_push_empty(*hellos);` | prepend, then copy version, role, zid, each locator as a string |
| locator-less | `if ((locator_count == 0) && exit_on_first) {` | not an answer for the lookup, recorded by the survey |
| first | `if (exit_on_first && (hellos != NULL)) {` | the lookup ends at its first Hello |

`_z_locators_by_scout` (`src/net/session.c` @ `_z_hello_slist_t *hellos = _z_scout_inner(what, *zid, &mcast_locator, timeout, true);`)
is the open's lookup: the same window with `exit_on_first`, the first Hello's locators copied
into the connect list (`_z_string_svec_copy(locators, &hello->_locators, true);`).

### 1.2 Its bytes [measured]

Whole bodies, every area of the explain report:

| body | B | of which |
|---|---:|---|
| `_z_scout_inner` | 2,977 | `scout.c` 1,992; inlined static vector, intmap, string, iobuf 985 |
| `_z_scout_process_hello` | 380 | |
| `_z_scout_wait_readable_*` (four) | 188 | |
| `z_scout` (`api.c`), `__z_hello_handler` | 549 | |
| `_z_scout` (`primitives.c`) | 173 | |
| the hello and closure doors of `api.c` (21 bodies) | 389 | |
| Hello decode, Scout encode (`message.c`, `transport.c`) | 735 | counted in pico's `codec` job |
| hello copy, move, check, clear, free | about 330 | `codec`, `language`, `sessions` |

The `scouting` job of the ledger is 3,197 B: `scout.c` 2,361 and the `z_scout`/hello names of
`api.c`. pico's Hello codec and its endpoint parse are counted in its `codec` and `text` jobs.

## 2. wz today

### 2.1 Layers

A `z_scout` of the cooperative engine on a host passes through six layers:

1. `wz_capi_pico::scout::z_scout`: closure apart, `ScoutConfig::read`, `resolve_snapshots`,
   `parse_multicast_locator`, then `window::run`.
2. `window::run` / `hold_table`: the process's static `HelloTable` (10,504 B of `.bss`) and
   read buffer (2,048 B), claimed under a mutex and a condition variable, then
   `wz_capi_coop::scout::run_scout`.
3. `wz_capi_coop::scout::window_hellos`: interfaces walked, `ScoutMembers` opened, then `pump`;
   `wz_capi_coop::scout_datagram::window` is a second copy of the same pump for one socket.
4. `ScoutWindowPlace<LentWindowState<CoopRuntime<C>>>::build_over`: the window built in place,
   its state reached by `PlacedActions` (a pointer), its record a `LentTable` (a pointer).
5. `ScoutingActions<R, K>`: four `R::Mutex` (trace, staged Scout, ignored counts, and the
   record's), generic over the runtime `R` for its locks and the record `K`; reached by
   `ActionsReach`, held by `WindowHolding`, bound by `ScoutActionsBinding<A>`.
6. `HelloTable` of `HelloRow`s: each row a decoded Hello with a 512 B locator text, filled by
   `HelloRow::keep` and read back by `HelloRow::locator_views` and `HelloFacts::locator`.

The machine is the SCE document `sources/session/scouting.scxml` (three states, four actions),
compiled to `ScoutingCompiled`. It is not the cost: its instance is 882 B whole. The cost is the
layers around it, each generic over something an image has one of.

### 2.2 Its bytes [measured]

The `scouting` job (owners matching `scout|hello`): 9,099 B.

| owner | B |
|---|---:|
| `wz_capi_pico::scout` (and its sub-owners) | 3,680 |
| `wz_session_core::scouting_host` (and its sub-owners) | 3,280 |
| `wz_runtime_posix::scouting` | 848 |
| `wz_capi_coop::scout` (and `window_hellos`) | 630 |
| `wz_codecs::{scouting_hello, scout, hello, scouting_scout}` | 364 |
| `wz_session_core::scouting` (the machine) | 282 |
| `wz_session_core::scout_initiator` | 15 |

Whole bodies, every area:

| body | B | where its bytes lie |
|---|---:|---|
| `z_scout` | 2,719 | doors 1,659, sessions 755, driver 274, codec 23, heap 8 |
| `wz_capi_coop::scout::window_hellos::<PosixUdpSocket, PosixClock>` | 2,787 | driver 1,292, sessions 1,141, language 328, transport 26 |
| `HelloTable::stage` | 1,198 | codec 696, sessions 502 |
| `ScoutConfig::read` | 1,091 | |
| `ScoutingCompiled<ScoutActionsBinding<PlacedActions<CoopRuntime<..>, LentTable>>>` (three bodies) | 882 | sessions 563, codec 170, transport 75, driver 74 |
| `HelloRow::locator_views` | 706 | |
| `hold_table` | 544 | |
| `z_hello_clone` | 529 | |
| `config_number` | 225 | |
| `drop_in_place::<KeptHello>` | 217 | |
| `parse_multicast_locator` | 212 | |
| `ScoutWindow::write_in` | 135 | |
| `HelloTable::empty_rows` | 131 | |
| `z_hello_locators` | 125 | |
| `locator_bytes`, `kept_text` | 124 | |
| eight small hello doors | 149 | |
| sum | 11,774 | |

What the disassembly of `z_scout` shows: five calls of the heap's `alloc`, ten of `dealloc`, a
`RawVec` reserve and `StringArrayEntry::copy_of`. They are `lend_hello`'s copy of a Hello with
more locators than `MAX_ADMIN_LOCATORS` (4) into `Vec<String>`; a window's row keeps up to
`SCOUT_HELLO_LOCATORS` (8), so a no-heap image scouts through the heap. And seven calls of
`kept_text`: the view table filled once per view, unrolled. `window_hellos` calls the machine's
`process_event` three times and enters and leaves the cooperative runtime's critical section
twice: the actions' four mutexes, in a window one thread pumps.

## 3. The structure

### 3.1 What stays SCE's

`sources/session/scouting.scxml` is the window's rules and stays as it is: `Idle`, `Sending`,
`AwaitingHello`, the four actions, the typed `exit_on_first` guard. Nothing moves out of the
document and no new document is needed; the generated `out/wz-session-core/scouting_sm.rs` is
not regenerated. The host keeps what the repository's split gives it (the document's header,
"Timeout ownership"): the sockets and the clock.

### 3.2 One window, one body

In `wz_session_core::scouting_host` (the module keeps its name: `scripts/lib/capability_cost_gate.py`
`COOP_SCOUT` and the ledger's `scout|hello` rule read it), in three modules of it: `window`,
`hello_table` and `hello_list`, which the old generic window lives beside until the last step
deletes it, so every step builds alone and nothing is renamed after:

```text
pub struct ScoutWindow {                 // window: concrete, one instance in a program
    machine: ScoutingMachine<WindowActions>,
    ignored: IgnoredCounts,
    started_ms: u64,
}
struct WindowActions {                   // plain values, 'static, no lock, no pointer
    params: ScoutParams,
    scout: Option<ScoutFrame>,           // scout_emit stages it
    trace: ScoutTrace,                   // record_hello marks the staged Hello taken
}
pub trait HelloRecord {                  // where a window keeps what it takes
    fn stage(&mut self, bytes: &[u8], exit_on_first: bool) -> bool;
    fn commit(&mut self);
    #[cfg(feature = "scout-rx-verdicts")]
    fn ignored(&mut self, why: ScoutRxIgnored);
}
pub trait ScoutIo {                      // a host's sockets and clock
    fn send(&mut self, scout: &[u8]) -> bool;
    fn drain(&mut self, buffer: &mut [u8], on_datagram: &mut dyn FnMut(&[u8])) -> bool;
    fn gone(&self) -> bool;              // no socket left to read
    fn wait(&mut self, ms: u32);
    fn now_us(&self) -> u64;
}
impl ScoutWindow {
    pub fn run(&mut self, io: &mut dyn ScoutIo, record: &mut dyn HelloRecord, buffer: &mut [u8]);
}
```

- `ScoutWindow::{open, sent, datagram(record, bytes), tick, resolved}` are today's free
  functions as methods of one concrete value, the record handed to the call that needs it rather
  than held. `datagram` stages into the record, raises `hello.received` with the mode, and
  commits when `record_hello_and_emit` ran (its count moved): the action marks the staged Hello
  taken, as `scout_emit` stages the Scout the host sends.
- `ScoutWindow::run` is the one pump: open, send by `io`, `sent` at the start rounded up to
  the millisecond, then read every waiting datagram, tick, wait when nothing arrived, until the
  machine is back in `Idle` or `io` has no socket left. It replaces `wz_capi_coop::scout::pump`
  and `wz_capi_coop::scout_datagram::window`, which are the same loop twice.
- The tokio host pumps the same `ScoutWindow` from its `select!` (`drive_scouting_until_resolved`
  takes `&mut ScoutWindow` and the `HelloList` it records in), so every host runs one window type.
- No `unsafe`: the window holds no borrow of its record and its actions reach nothing.

### 3.3 The record: the Hello's own bytes

`HelloTable` keeps each Hello it takes as the datagram it arrived in, in one byte arena, and is
read through the codec's view of those bytes (`ScoutingHelloView`, whose locators are a
`ListView` walking the wire bytes in place). `stage` reads the datagram with the one
`read_hello` (chain admission included), checks the zid and `hello_advances_window`, and copies
it after the recorded ones when it fits; `commit` counts it. A delivery and an open's lookup read
an entry with the same `read_hello` and walk its locators, each kept or skipped by the rule rows
keep today: at most `SCOUT_HELLO_LOCATORS`, each at most the `MAX_LOCATOR_LEN` the runtime
limits state, a longer one skipped and counted, never cut.

- Bounds: `MAX_SCOUT_HELLOS` entries, and `MAX_SCOUT_HELLOS * HELLO_RECORD_BYTES` bytes, where
  `HELLO_RECORD_BYTES` is the wire length of the largest Hello a row holds today (header, version,
  role byte, a 16 B zid, the count, `SCOUT_HELLO_LOCATORS` locators of `MAX_LOCATOR_LEN` and
  their lengths): 540 B on the default limits (3 + 16 + 1 + 8 x 65), so the arena is 8,640 B
  against today's 10,504, and with the entries' ends and counts (152 B) and the read buffer
  (2,048 B) the scout's static memory is 10,840 B. No limit is added.
- The longest locator is read from the build's runtime limits (`RuntimeLimits::BUILD`), as rows
  read it today: no caller states another (`HelloTable::limit_to` has none), so the table keeps
  no quota of its own.
- The table's all-zero bytes are an empty table, so its static is `.bss` built by `const`, and
  `init_in`, `empty_rows` and the placeholder zid go.
- `HelloList` (the heap record of the tokio host and of tests) implements the same trait with
  `Vec<ScoutedHello>` and its first-wins dial target, as `HelloList` does today.

### 3.4 The doors

- `z_scout` and `locators_by_scout` keep their reading of the config and the claim on the
  static table and buffer (`hold_table`). The coop window builds its `ScoutIo` (the host's
  members, or one datagram socket with `scout-mcu`) and calls `ScoutWindow::run`.
- Delivery walks the arena's entries last first and lends each to the callback through a table
  of `SCOUT_HELLO_LOCATORS` views on the stack, filled in one loop. A coop build holds no Hello
  with more locators than that, so it has no copying branch and calls no allocator. The tokio
  build, whose `ScoutedHello` has no bound, keeps its copying branch under `engine-tokio`.
- `FirstHello::views` reads the first entry by the same reader. `z_hello_clone`, `KeptHello`
  and the hello doors stay as they are.

### 3.5 The host's sockets

`wz-capi-coop` implements `ScoutIo` twice, each a value of a socket type and the clock: over
the host's `ScoutMembers<S>` (`wz_runtime_posix::scouting`, unchanged: `send` from every
asking member, at least one sent is sent; `drain` from the cursor round the members, a member
whose read fails dropped; `wait` over the set made with the members), and over one
`DatagramSocket` for `scout-mcu` (a failed read leaves it with no socket, a datagram longer than
the buffer read cut to it, as today). Both are generic over the socket type, which an image has
one of: the typed shell outside the non-generic window.

## 4. What the change removes

| removed | B [measured] |
|---|---:|
| `ScoutWindowPlace`, `ScoutWindow::write_in` | 135 |
| `HelloTable::empty_rows`, `init_in`, the placeholder zid | 131 |
| `HelloRow` and its text: `keep`, `copy_from`, `start_of`, `locator_views`, `kept_text`, `HelloFacts::locator` (the 8 inlined copies `deploy/inline_copies.json` rows) | 752 and the row's share of `stage` |
| `lend_hello`'s copy into `Vec<String>` in a coop build, and the unrolled view fill | about 1,500 of `z_scout` [estimate] |
| the actions' four `R::Mutex` and the critical section around each | the driver's 74, and the sessions' share of the machine and `window_hellos` |
| `ScoutingActions<R, K>`, `ActionsReach`, `WindowHolding`, `PlacedActions`, `LentTable`, `SharedWindowState`, `LentWindowState`, `ScoutActionsBinding<A>`, `ScoutEngine<A>`, `new_scouting_engine`, the free `open_window`/`window_*` functions | types; the tokio image's `Arc` and mutexes |
| `wz_capi_coop::scout::pump`, `wz_capi_coop::scout_datagram::window` | one of the two pumps |
| the `unsafe` of `LentTable::get`, `PlacedActions::reached`, `write_in`, `build_with`, `init_in`, `empty_rows`, `HelloTable::recorded`, and the `Send`/`Sync` impls of both pointers | none left in the window |

## 5. Targets

### 5.1 Bodies [estimate]

| body | today | target |
|---|---:|---:|
| `z_scout` | 2,719 | 1,000-1,200 |
| the window path (`window_hellos`, the machine, `write_in`; after: members, `ScoutWindow::run`, the machine) | 3,804 | 2,250-2,750 |
| `stage` (the decode stays inside) | 1,198 | 900-1,000 |
| the row's read (`locator_views`, `kept_text`, `empty_rows`; after: the entry's walk) | 883 | 200-300 |
| unchanged (`ScoutConfig::read`, `hold_table`, `z_hello_clone`, `config_number`, `KeptHello`'s drop, `parse_multicast_locator`, the hello doors) | 3,170 | 3,170 |
| sum | 11,774 | 7,500-8,400 |

### 5.2 Cases

| case | measure | today | target |
|---|---|---:|---:|
| `pico-api-coop-nostd` | the `scouting` job | 9,099 | 5,800-6,400 |
| `pico-api-coop-nostd` | the image | 586,465 | at least 3,400 smaller; no other job larger |
| `pico-api-coop-nostd` | the scout's static memory (`TABLE` + `BUFFER`) | 12,552 | at most 10,900 |
| `pico-client-coop-nostd` | the image (no `scout`) | 186,416 | not larger |
| an image of `scout-mcu` (one socket) | the `scouting` job | not read | smaller than today |
| the tokio images | the scouting bodies | not read | not larger |

The ledger's -5 to -6 KB for the job is not reached by structure. Against pico's 3,197 the job
keeps what pico counts in other jobs (the Hello and Scout codec, 364 here and 735 there; the
group's parse, 212 here and pico's endpoint parse under `text`), the claim on the static table
(544, which pico, on the heap, has no need of), `z_hello_clone` into a pool slot (529 against
pico's copy of 9 and its `_z_hello_copy`) and the config's number reader (225 against `strtol`).
Section 6 names the one further saving that changes a behaviour.

## 6. Decisions for GO

- **D1. The window holds no record.** The record is handed to `datagram`, and the window commits
  the staged Hello when the action counted it. Alternative: the actions keep a pointer to the
  record in a small `unsafe` module (Miri-proven), the duty performed inside the action; it
  keeps an `unsafe` the chosen form does not need and a borrow across the tokio host's awaits.
- **D2. The record is the Hello's bytes.** The bounds become `MAX_SCOUT_HELLOS` entries within
  `MAX_SCOUT_HELLOS * HELLO_RECORD_BYTES` bytes, read through the codec's view. zenoh-pico bounds
  a Hello by nothing but its datagram and its heap: the decoder reads every locator the count
  names (`src/protocol/codec/message.c` @ `*a_loc = _z_locator_array_make(len);`), the record
  makes a vector of that many (`src/session/scout.c` @
  `hello->_locators = _z_string_svec_make(locator_count);`) and copies each, and a locator it
  cannot copy refuses the whole Hello (`_Z_CLEAN_RETURN_IF_ERR(ret, *hellos = _z_hello_slist_pop(*hellos));`),
  never a part of it. A row that kept `SCOUT_HELLO_LOCATORS` of a Hello and dropped the rest was
  a wz bound with no counterpart there; a record of the Hello's bytes keeps the Hello whole, and
  the bounds apply only where wz lends from fixed storage: a delivery's views
  (`SCOUT_HELLO_LOCATORS`) and the longest locator (`MAX_LOCATOR_LEN`), each locator not lent
  counted on its Hello (`HelloSummary::skipped`). One edge changes: a Hello longer than a row
  took one row and skipped its excess; it now takes its bytes, so a window full of such Hellos
  records fewer of them, each one that does not fit counted (`HelloTable::refused`), as pico
  counts nothing it cannot copy but returns its error. Alternative: keep decoded rows, built
  from the view; it keeps about 900 B of the target.
- **D3. A coop delivery lends from views alone** (§3.4): no heap copy in a no-heap image.
- **D4. The tokio host moves onto the same window in this lane**, so no old window stays beside
  the new one (`wz-runtime-tokio` `scouting_glue`, `scouting_autoconnect`, `reconnect_scout`;
  `wz-capi-core` `scouting`, `scouting_node`; `wz-ap-demo`'s scout role and runner; their
  tests).
- **D5. The claim stays.** The static table and buffer are claimed as today (another thread's
  window waited for within the budget, a scout from a scout's callback refused). zenoh-pico's
  scout holds everything in its caller's frame and heap (`src/session/scout.c` @
  `_z_scout_t scout;`, its read buffer `_z_zbuf_make(Z_BATCH_UNICAST_SIZE)`), with no lock, so
  two threads' scouts run at once and each is answered: neither waits nor is refused. A second
  scout that waits still gets every answer, later and within its own budget; one refused would
  fail a call pico answers. Waiting is the nearer of the two, so the further saving, a slot of
  the process pool in place of the mutex and condition variable (about -450 B), which refuses a
  second concurrent scout, is not taken.
- **D6. `scouting.scxml` is unchanged** and nothing is regenerated.

## 7. Steps

Each step builds alone; the old window is deleted in the last.

| step | crates | what | tests |
|---|---|---|---|
| S1 | `wz-session-core` | `ScoutWindow`, `WindowActions`, `HelloRecord`, `ScoutIo`, the byte-arena `HelloTable`, `HelloList` on the trait, in `scouting_host::{window, hello_table, hello_list}` beside the old window | a scripted `ScoutIo`: Scout bytes, budget kept to the millisecond, failed send ends at once, every member gone ends, exit-on-first ends at the first, a locator-less Hello does not end the lookup and is recorded by the survey, undecodable and non-Hello counted, chain refused by the build's rule, count and byte bounds refused and counted, delivery last first, a locator over `MAX_LOCATOR_LEN` skipped and counted, ninth locator skipped |
| S2 | `wz-runtime-posix`, `wz-capi-coop` | `ScoutMembers` and the one-socket host as `ScoutIo`; `run_scout`/`scout_first` over `ScoutWindow::run` | the members' tests kept; the coop window's tests over loopback responders kept |
| S3 | `wz-capi-pico` | the door over the arena; views-only lending in a coop build; `FirstHello` over the reader | the scout tests and `open_scouts_for_a_locator` kept; a Hello of `SCOUT_HELLO_LOCATORS` locators lent with no allocation |
| S4 | `wz-runtime-tokio`, `wz-capi-core`, `wz-ap-demo` | the tokio drive over `ScoutWindow` and `HelloList` | `scouting_glue` tests, `scouting_multicast_loopback`, the C ABI's `scouting_open`/`scouting_ttl`/`scouting_autoconnect` kept |
| S5 | `wz-session-core` and every user | the generic window deleted; `deploy/inline_copies.json` loses the `scouting_host::locator` rows; the census notes (`docs/zenoh-logic-as-sce-kinds/S1.md`, `S7.md`) name the new bodies | the crates' tests; the measured images |

Each commit is checked by the lane one crate at a time, with the feature sets it gates
(`scouting-active`, `scout-rx-verdicts`, `scout-group-socket`, `scout`, `scout-mcu`,
`engine-tokio`). Measuring is the coordinator's.

## 8. Accepted when

1. `pico-api-coop-nostd`: the `scouting` job at most 6,400 B; the image at least 3,400 B smaller;
   no other job larger.
2. `pico-client-coop-nostd`: not larger.
3. The receive's instructions do not grow: no file of the session's receive path changes, and the
   Ir reading of the receive lane is not higher.
4. No old path beside the new: none of the names of section 4 remains in the tree, one pump
   (`ScoutWindow::run`) and one window type serve every host, and one machine instance is linked in an
   image.
5. The scout's static memory at most 10,900 B.
6. Behaviour: the delivery order (after the window, last first), both arms of `exit_on_first`,
   the refusals and counts, and every scouting test kept; the one edge of D2 named in its tests.

## 9. Overlaps

- **PO** (`po-d5-1202`): changes `lend_hello`'s copying branch (`HelloState::new` over
  `try_box`) in `crates/wz-capi-pico/src/scout.rs`. S3 removes that branch from a coop build;
  under `engine-tokio` it stays and takes PO's form. Whichever lands second takes the other's
  commit by cherry-pick.
- **U3** (closed link set) names `CoopRuntime<Clock, dyn BoxedLinkDriver>` as the window's
  runtime parameter; this lane removes the parameter, and U3 has nothing left there.
- **cap-frame-1202** reorders `HelloTable`'s fields; the table is rewritten here, so that hunk
  is superseded.
- **D8** (panic and heap): the window loses `build_with`'s panic and the scout its allocations in
  a coop build.
- **mem-provider-1203**: the arena stays a static claimed per window; a memory provider can lend
  it later through the same `HelloTable` (§3.3), with no change to the window.
- **U1, D1, D4, D7, D9**: no shared body.

## 10. Not read

- No image of `scout-mcu` and no tokio image was measured for this note.
- The targets of section 5 are estimates from the bodies of section 2; the arena's read and the
  pump's `dyn` calls are not measured until S3.

## 11. After S5: where the job's bytes lie, and S6

### 11.1 The reading [measured]

`pico-api-coop-nostd` at `6f6faedabc` (S5), the coordinator's explain report on the host of every
other reading: the `scouting` job 7,673 B against zenoh-pico's 3,197 (+4,476); the image
584,457 B (-1,982 from 586,439). Section 8's conditions 1 (at most 6,400) and the image's 3,400
are not met. By owner and body (bytes of the job, whole body in brackets):

| owner | B | bodies |
|---|---:|---|
| `wz_capi_pico::scout` (and its sub-owners) | 3,371 | `z_scout` 949 (1,945), `ScoutConfig::read` 630 (1,091), the open's lookup in `open_request` 443 and `z_open` 92, `z_hello_clone` 433 (529), `hold_table` 366 (544), `config_number` 225, the hello doors 233 |
| `wz_session_core::scouting_host::hello_table` (and subs) | 1,091 | the delivery inlined in `z_scout` 358, `TableHello::read` 312 (519), `stage` 200 (225), `commit` 144 |
| `wz_session_core::scouting_host` (and subs) | 811 | `z_scout` 251, `parse_multicast_locator` 212, `read_hello` 201 (761) |
| `wz_runtime_posix::scouting` | 815 | `<HostIo as ScoutIo>::drain` 539 (739), `ScoutMembers::open` in `window_hellos` 276 |
| `wz_session_core::scouting_host::window` | 662 | `ScoutWindow::run` in `window_hellos` 485 (1,696) |
| `wz_capi_coop::scout` (and subs) | 430 | `window_hellos` 300, `HostIo` 102 |
| `wz_codecs::{scouting_hello, hello, scout, scouting_scout}` | 366 | the Hello decode in `read_hello`, the Scout encode in the machine |
| `wz_session_core::scouting` (the machine) | 127 | |

zenoh-pico's 3,197: `src/session/scout.c` 2,361 (`_z_scout_inner` 1,992, `_z_scout_process_hello`
255, the four `_z_scout_wait_readable_*` 114) and the `z_scout`/hello names of `src/api/api.c`
836 (`z_scout` 451, 21 hello and closure doors 385).

What the inline frames of `z_scout` show (1,945 B whole): the drop of an owned `HelloState`
(120) and of an owned `StringArrayState` (110) for the lent hello and array of every delivery,
which own nothing but whose address the callback is handed; the delivery's reversed iterator of
entries, each bound checked twice (351); a second copy of `parse_multicast_locator` (264) beside
its own body; the claim's lock and wake (128), again in `open_request` (107). `ScoutConfig::read`
holds the config lookup and the ASCII trim three times (about 420) and a copy of `stated_zid`
(313) that `open_request` holds too. `TableHello::read` checks and copies the zid `stage` already
checked (`SessionZid::new`, 142 with the copies it inlines).

### 11.2 What the job holds that zenoh-pico counts elsewhere (B, the ruler)

The ledger places a byte by its owner, and wz's owners of this work are named `scout`, where
pico's are not (`deploy/size_ledger.json` @ `{"job":"scouting","owner":"scout|hello"}`, the wz
row before `^wz_codecs` and `wz_runtime_posix`). The same work, pico's side counted in another job:

| work | wz B in the job | zenoh-pico (file @ needle) | its job |
|---|---:|---|---|
| Hello decode, Scout encode | 366 | `src/protocol/codec/message.c` @ `z_result_t _z_hello_decode(_z_s_msg_hello_t *msg, _z_zbuf_t *zbf, uint8_t header) {` | `codec` |
| the scout's sockets: open, send, read | 815 | `src/session/scout.c` @ `return _z_open_link(link, locator, NULL);`; `src/link/link.c` @ `size_t _z_link_recv_zbuf(const _z_link_t *link, _z_zbuf_t *zbf, _z_slice_t *addr) {` | `links` |
| the group's parse | 212 | `src/session/scout.c` @ `_Z_RETURN_IF_ERR(_z_endpoint_from_string(&endpoint, locator));` | `text` |
| the open's lookup | 601 | `src/net/session.c` @ `static z_result_t _z_locators_by_scout(` | `session` |
| sum | 1,994 | | |

### 11.3 What wz does that zenoh-pico does not (A, the contract)

| difference | wz B in the job | basis (file @ needle) |
|---|---:|---|
| the claim on the static table and buffer (D5): no heap, so one table a window at a time | 366 | zenoh-pico's window lives in its caller's frame and heap: `vendor/zenoh-pico/src/session/scout.c` @ `_z_scout_t scout;`, `*hellos = _z_hello_slist_push_empty(*hellos);` |
| `z_hello_clone` into a slot of the process pool | 433 | pico copies on the heap, counted in `codec`: `vendor/zenoh-pico/src/protocol/core.c` @ `z_result_t _z_hello_copy(_z_hello_t *dst, const _z_hello_t *src) {` |
| the config's numbers read by the image | 225 | pico calls the C library's reader, outside its text: `vendor/zenoh-pico/src/api/api.c` @ `timeout = (uint32_t)strtoul(opt_as_str, NULL, 10);` |
| sum | 1,024 | |

Like for like, the job is 7,673 - 1,994 - 1,024 = 4,655 against 3,197: +1,458, which is the
structure's to take.

### 11.4 S6: every body once, and nothing a lent value never holds

| part | crate | change | job [estimate] | image [estimate] |
|---|---|---|---:|---:|
| a | `wz-capi-pico` | the lent array and the lent hello of a delivery are `ManuallyDrop`: they own nothing, so no drop of an owned one is linked | -220 | -220 |
| b | `wz-session-core` | `HelloTable::deliver_in_upstream_order` walks the ends from the last down, each Hello starting where the one before it ends | -270 | -270 |
| c | `wz-session-core` | `parse_multicast_locator` out of line: one body for the scout and the open's lookup | -250 | -250 |
| d | `wz-capi-pico` | one out-of-line `config_text` (lookup and trim) for the scout's three keys; `stated_zid` out of line, one body for the open and the scout | -280 | -580 |
| e | `wz-capi-pico` | the claim's release out of line, one body for the scout and the open's lookup | -160 | -160 |
| f | `wz-capi-pico` | `z_scout` over `scout_for`, which answers a code: the closure's drop at one place for every exit | -40 | -40 |
| g | `wz-session-core` | `HelloSummary::zid` lends the zid where the table keeps it, which `stage` checked: no second check or copy | -80 | -200 |
| sum | | | about -1,300 | about -1,700 |

The job about 6,370 B and the image about 3,700 B under the lane's base `18d8d16872` (586,439)
[estimate]; both at the edge of section 8, so the reading decides. No behaviour changes: the refusals (a stated id the open
refuses, a group no window can scout on, a config whose policies the open refuses) each run the
closure's drop once, as before, and a test of each holds it; the delivery order is tested over
Hellos of different lengths.

### 11.5 Not taken in S6

- The table's second decode: `TableHello::read` reads the Hello's bytes again where `stage`
  read them. A record of the decoded Hello reads it once, about -300, and is D2's alternative
  (decoded rows); it is the coordinator's to reopen.
- `ScoutMembers::drain` compacting the members a failed read lost (739 whole, B): zenoh-pico
  keeps a link whose read failed (`vendor/zenoh-pico/src/session/scout.c` @
  `_Z_ERROR("Failed to receive scouting message from link %zu: %d", i, ret);`); keeping a lost
  member out of the wait instead of moving the rest is a change of `wz-runtime-posix`, and its
  bytes are counted in pico's `links`.
