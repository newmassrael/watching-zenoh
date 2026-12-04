# Scouting on primitives: the scouting bodies against zenoh-pico's (S0)

Status: reading, written 2026-12-04 on `origin/main` at `ebab13ef90`. Lane `scout-1204`, the next
job of the work table after advanced. This note maps each body the scouting job links to the
zenoh-pico body that does the same work, names where the two are built differently, and orders the
units that follow. Nothing in it is built yet.

## 1. The numbers

The work table of 2026-12-02 (claudedocs/size-whole-image-breakdown-2026-12-02.md, not in the tree;
build `int-1202w2`) gives the scouting job, api image, as wz 9,194 B against zenoh-pico 3,197 B
(+5,997), and on the increment over the client 9,194 against 2,869 (+6,325). The job is assigned by
owner (`deploy/size_ledger.json`, rule `scout|hello` on the wz side; `scout` and the
`z_scout`/hello names of `src/api/api.c` on the pico side), and the ledger holds the api image at
`wz_at_most` 8,983.

This note reads the size ledger's explain of `pico-api-coop-nostd` built 2026-12-03 at the pin
`6a881c21dad1` (build `size-main-1202`). Two readings of it:

| reading | wz | zenoh-pico | excess |
|---|---:|---:|---:|
| job by owner (the ledger's rule) | 7,117 | 2,812 | +4,305 |
| bodies named for the job (`scout`, `hello`), every owner inside them, codec included | 8,210 | 5,292 | +2,918 |
| the same, with what the open's lookup inlines into `open_request` | 8,797 | 5,292 | +3,505 |

The second reading is the one the units below are measured on: it counts each body whole, wherever
its bytes are owned, so a unit that moves bytes between owners shows no gain. zenoh-pico's lookup at
open (`_z_locators_by_scout`, `src/net/session.c`) is in its session job and is not in its column.

## 2. The primitives each library builds scouting from

| work | zenoh-pico | wz |
|---|---|---|
| a socket per interface | the link layer: `_z_open_link`, or `_z_new_link_udp_unicast` with the interface in the endpoint's config (`src/session/scout.c` @ `static z_result_t _z_scout_open_link(`) | the multicast plan of the group links: `bind_scout_asker` over `Plan::pinned_v4` and, under `scout-group-socket`, `bind_scout_group` (`crates/wz-runtime-posix/src/multicast.rs`) |
| the interfaces | `_z_udp_unicast_interface_iterator_*` | `interfaces::walk_multicast_interface_addresses` |
| the set of sockets | a static vector of `Z_MAX_NUM_SCOUT_INTERFACES` links (`_z_scout_links`) | `ScoutMembers`: two `BoundedVec`s, the members and their poll entries (`crates/wz-runtime-posix/src/scouting.rs`) |
| waiting | the transports' `_z_socket_wait_readable` over an iterator, which fills a ready mask (`_z_scout_wait_readable`) | `ReadableAmong::wait_readable_among`, one `poll` of its own (`crates/wz-runtime-posix/src/net/scouting.rs`) |
| the Scout | `_z_s_msg_make_scout` and the scouting encoder into a 32-byte `_z_wbuf_t` | `scout_frame`: the generated `ScoutingScoutWire` into a `ScoutFrame` of its own bytes |
| the window | one `while (z_clock_elapsed_ms(&start) < timeout)` loop (`_z_scout_inner`) | the SCE machine of `sources/session/scouting.scxml` (`ScoutWindow`), pumped by `ScoutWindow::run` over `dyn ScoutIo` |
| a Hello | decoded once (`_z_scouting_message_decode`) and copied into a heap list of `_z_hello_t`, each locator a heap string (`_z_scout_process_hello`) | its datagram copied into a static arena (`HelloTable::stage`/`commit`), and read again at delivery (`TableHello::read`) |
| delivery | `_z_scout` pops the list, newest first, and calls the closure (`src/net/primitives.c`) | `HelloTable::deliver_in_upstream_order`, last responder first, each Hello lent as a `HelloState` over views on the frame |
| a hello the program keeps | `_z_hello_copy` / `_z_hello_move` / `_z_hello_free` on the heap | `KeptHello` in a slot of the process pools, its locators copied into its own text |
| config | `_z_config_get` and `strtol`/`strtoul` (libc, outside the count), read twice (`z_scout` and `_z_locators_by_scout`) | `ScoutConfig::read` once, `config_text`, `config_number` (its own integer reader), and the session's policy snapshot |
| the group's locator | `_z_endpoint_from_string` (the text job) | `parse_multicast_locator` over `endpoint::read_endpoint` and `address_text::read_socket_addr` |

## 3. The per-body map

Bytes are whole bodies of the explain above (every owner inside each). zenoh-pico lines are of
`vendor/zenoh-pico` at `6a881c21`.

| zenoh-pico body | B | wz body | B | note |
|---|---:|---:|---:|---|
| `z_scout` (`src/api/api.c:810`) and its string template | 533 | `z_scout` (`crates/wz-capi-pico/src/scout.rs`), with `scout_for`, `run_scout`, `window::run`, `lend_hello`, `lend_locators` and `HelloTable::deliver_in_upstream_order` inlined | 1,279 | D6, D7 |
| `_z_scout` (`src/net/primitives.c:79`) | 139 | (in `z_scout`: the delivery, 331 of it) | - | |
| `_z_locators_by_scout` (`src/net/session.c:50`), session job | - | `locators_by_scout`, `window::first`, `scout_first` inlined into `open_request` | 587 | D8 |
| `_z_scout_inner` (`vendor/zenoh-pico/src/session/scout.c` @ `_z_hello_slist_t *_z_scout_inner(`) with `_z_scout_init` (140), `_z_scout_init_links` (91), `_z_scout_add_link` (77), `_z_scout_open_link` (48), `_z_scout_send` (165), `_z_scout_read` (297), `_z_scout_recv` (277), `_z_scout_clear` (181) inlined, and the vector, bit vector, intmap, string and iobuf templates | 2,977 | `window_hellos` (`crates/wz-capi-coop/src/scout.rs`): `ScoutMembers::open`, the interface walk, `ScoutWindow::run`, `HelloTable::clear` | 1,807 | D1, D5 |
| (in `_z_scout_read`/`_z_scout_recv`) | - | `<HostIo as ScoutIo>::drain` (`ScoutMembers::drain`) | 690 | D5 |
| the four `_z_scout_wait_readable_*` callbacks (`vendor/zenoh-pico/src/session/scout.c` @ `static void _z_scout_wait_readable_reset(`) | 188 | (`wait_readable_among`, inlined into `window_hellos`) | 19 | |
| - | - | `ScoutingCompiled::process_event`, `process_event_with`, `ScoutWindow::run::{closure#1}` | 683 | D1 |
| `_z_scout_process_hello` (`vendor/zenoh-pico/src/session/scout.c` @ `z_result_t _z_scout_process_hello(`) | 309 | `HelloTable::stage` and `commit` (`crates/wz-session-core/src/scouting_host/hello_table.rs`) | 384 | D3 |
| `_z_scouting_message_decode_na`, `_z_hello_decode_na`, `_z_whatami_decode` (`src/protocol/codec/`) | 462 | `read_hello` (`crates/wz-session-core/src/scouting_host.rs`), the chain admission inside it (158) | 768 | D9 |
| - | - | `TableHello::read` | 368 | D3 |
| - | - | `window::hold_table` and the claim's `release` | 434 | D4 |
| (`_z_config_get`, `strtol` in libc) | - | `ScoutConfig::read`, `config_number`, `config_text` | 613 | D7 |
| (`_z_endpoint_from_string`, text job) | - | `parse_multicast_locator` | 184 | boundary |
| `_z_hello_copy`, `_z_hello_move`, `_z_hello_check` (`src/protocol/core.c:99`, `core.h`), `_z_hello_free`, `_z_hello_clear` (`src/net/memory.c`), `_z_hello_elem_clear` | 312 | `z_hello_clone`, `drop_in_place::<KeptHello>`, `locator_bytes`, `z_hello_locators` and the small hello doors | 991 | D6 |
| `_z_s_msg_make_hello`, `_z_scout_decode`, `_z_s_msg_copy_hello` (the side that answers a Scout, linked whole by pico) | 358 | (nothing: the image answers no Scout) | 0 | |

## 4. Where the two are built differently

- **D1. The window is a machine.** zenoh-pico's window is one loop. wz's is the generated machine
  of `scouting.scxml` (Idle, Sending, AwaitingHello) over `WindowActions`, pumped by one loop
  over `dyn ScoutIo` and `dyn HelloRecord`: two hosts (the posix members, and
  `crates/wz-capi-coop/src/scout_datagram.rs` on one datagram socket for `scout-mcu`) and two
  records (`HelloTable`, and `HelloList` on the heap for the tokio engine). The machine stays
  under the ruling of 2026-11-29 on compiled machines (adoption is the measure's); it costs
  683 B of bodies.
- **D2. The send rule is the same.** At least one socket sent the Scout, as `_z_scout_send`
  says. No difference.
- **D3. The record keeps bytes and reads them twice.** zenoh-pico decodes a Hello once and copies
  each locator onto the heap. wz has no heap: it copies the datagram into a static arena when the
  machine takes it and reads it again through the codec's view at delivery and at the open.
  The second read is `TableHello::read` (368 B); it is the price of holding no decoded form.
- **D4. The table is static and claimed.** zenoh-pico's scout state lives on the caller's stack
  and its list on the heap, so two threads never share one. wz's table and read buffer are
  static (no heap, and no stack frame of the batch's size), so a window holds them by a claim:
  a mutex word, a condition variable, a wait bounded by the window's budget and a refusal of
  re-entry from a scout's callback (434 B). Kept: it follows from D3.
- **D5. The members are read differently.** zenoh-pico waits on all links, then reads ONE
  datagram from each ready link, and keeps a link whose read fails (it logs and goes on). wz
  waits on all members, then drains EACH member until it would block, starting from a cursor that
  turns each round so a busy socket cannot starve the others, and removes a member whose read
  fails, moving the members and their poll entries down together (`ScoutMembers::drain`,
  690 B, and 246 B of `BoundedVec` in `window_hellos`). zenoh-pico's shape is fair without a
  cursor, because a ready socket gives one datagram per round, and needs no removal if a failed
  member's entry is set to be ignored by the wait.
- **D6. A hello has three forms.** zenoh-pico has one `_z_hello_t`, lent to the closure by
  pointer and copied by `_z_hello_copy`. wz lends a `HelloState` over a table of views built on
  the frame for each delivery, keeps a `KeptHello` in the process pools for `z_hello_clone`
  (its locators copied one by one into its own text), and boxes a `HelloState` with owned
  strings for the tokio engine and builds without the pools. The `KeptHello` owns nothing, yet
  its type holds the owned forms' fields (`HelloState::_owned`, `StringArrayState`'s owned
  variant), so the image links a drop of it (205 B) that never frees anything.
- **D7. The config is read by wz's own readers.** zenoh-pico reads numbers with `strtol` from the
  C library, which its column does not count; wz carries its own (`config_number`, 225 B). The
  scout also resolves the session's policy snapshot, because four wz contracts are policies of the
  scout (`scout-group-socket`, `scout-rx-verdicts`, `scouting-ext-read-past`,
  `ext-body-rules`), each off unless asked for. Reading them costs a build that does not carry
  the capabilities nothing: a policy whose domain is one value is read as a constant
  (`Bound::get`, `crates/wz-session-core/src/policy_binding.rs`), so there is no unit in them.
- **D8. The open's lookup is counted here.** zenoh-pico's `_z_locators_by_scout` is in its
  session job; wz's lives in the scout module, so its 587 B inside `open_request` count as
  scouting. A boundary of the ledger's rules, not a design difference.
- **D9. The Hello's chain is admitted.** `read_hello` shows each extension of a Hello to the
  chain admission the session's control reads use (158 B); zenoh-pico skips unknown extensions in
  its decoder. A wz contract.

## 5. Units

Each unit is measured on the bodies of section 3 and has a test that goes red when the structure
it removes comes back.

| unit | what | zenoh-pico counterpart | target (api) |
|---|---|---|---:|
| SC1 | the kept hello holds nothing to drop: its hello and its array are lent forms of its own text, so their owned forms' drop is not linked for it | `_z_hello_free` / `_z_hello_clear` (`src/net/memory.c:19`) | -190 B |
| SC2 | members read as zenoh-pico reads its links: one datagram per ready member per wait, a failed member's entry ignored by the wait, no cursor and no removal | `_z_scout_read` (`vendor/zenoh-pico/src/session/scout.c` @ `static z_result_t _z_scout_read(`) | -350 to -450 B |
| SC3 | folded: a kept hello of the Hello's datagram would refuse a clone of a Hello with more locators than it keeps, which `_z_hello_copy` (`src/protocol/core.c:99`) copies whole, and a host without the datagram would keep a second path | `_z_hello_copy` | 0 |
| SC4 | one prologue for `z_scout` and the open's lookup (config, group, ask, clock, claim), out of line | `z_scout` / `_z_locators_by_scout` | -250 to -400 B |

Together -1.1 to -1.5 KB of the +2.9 KB of bodies (+3.5 KB with the open's lookup). What is left
is D1, D3, D4, D7 and D9, contracts and choices this note names and does not remove, and the
boundary of D8.
