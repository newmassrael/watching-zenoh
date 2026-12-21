# Connectivity and scouting against zenoh-pico's cost

Status: in progress, 2026-12-22.

Why the API twin's connectivity and scouting steps cost more than zenoh-pico's, read by body and
by cause (sections 1 to 3), the structure that answers it (section 4), its steps (section 5) and
what is open (section 6). It follows `feat-conn-scout.md` (the planes' structure) and takes over
`docs/size/win-budget/lang-rt.md` L2 and the first half of L3. The code owns what landed
(`crates/wz-session-core/src/address_text.rs`, `text_out.rs`, `face.rs`); `ext-connectivity.md`
carries the connectivity step on from here.

## 1. The reading

`size_ledger_gate.py --per-feature pico-api-coop-nostd` on `cd4e64b41a` (2026-11-28), from
`pico-client-coop-nostd` (`os-host`, `link-udp`), one feature a step:

| step | wz | zenoh-pico | wz - pico | areas, wz - pico |
|------|---:|-----------:|----------:|------------------|
| 1 +scout (`Z_FEATURE_SCOUTING`) | +21,671 | +4,850 | +16,821 | doors +6,874, driver +3,460, sessions +2,180, transport +1,818, language +1,464, codec +1,025 |
| 9 +connectivity (`Z_FEATURE_CONNECTIVITY`) | +43,290 | +17,378 | +25,912 | sessions +14,715, language +6,729, driver +4,435, doors +2,385, codec +6, transport -2,358 |

zenoh-pico's connectivity is doors +10,316, language +3,330, transport +2,994 and sessions +582:
its doors and the peer's text, written once as the peer is made
(`vendor/zenoh-pico/src/transport/peer.c` @ `(void)_z_transport_make_endpoint(`), and nothing
of a session's own. Its scout is sessions +2,735 (`_z_scout_inner` and its static helpers),
language +1,422 and doors +582 (`z_scout`).

## 2. The bodies

Read off the step libraries the report built (`pico-client-coop-nostd+<n>/`), `nm -S` of
each against the step before it: +2 (the base) against +3 (`scout`), and +10 (`advanced`) against
+11 (`connectivity`). Sums: `scout` +21,786 of function bytes, `connectivity` +44,450.

### 2.1 Connectivity

| body | bytes | what it is |
|------|------:|------------|
| `CoopEngine::drive_link` | +4,691 (3,436 to 8,127) | a face's row built as it comes up (`UpFacts::of_actions`, `FaceLinkRow::each_of_actions`) and copied as it goes (`note_went`), inlined into the life's carrier |
| `CoopEngine::deliver::{closure#0}` | +4,311 (2,153 to 6,464) | the hand-out: the lowest stamp over every place, the row taken out, moved and told, its drop |
| `<FaceLinkRow as Clone>::clone` | 3,701 | six texts of the row (`RowText`, `GroupRowText`), each a `heapless::String` cloned a byte at a time, and their heap arms |
| `wz_capi_pico::connectivity::link_of_row` | 3,581 | a link's two ends written at the door, through `dyn TextOut` into a `FixedText<64>` and again into a `String` past it |
| `z_open` | +3,147 | the hub, the group's text (`GroupText`, by `PicoEndpoint::read` and `write_text`) and the hub's watch, at every open |
| `Connectivity::declare` | 2,367 | a listener's place, its history read in the engine's span |
| `text_out::ipv6_text` | 1,608 | an IPv6 end's groups (one body for every sink already) |
| `CoopEngine::poll_groups`, `GroupEvents::event` | +1,412, +1,238 | a group member's arrival and departure held untold, its row admitted against the rows held |
| `FaceLinkRow::of_group_member` | 1,171 | a member's row, the group's locator and endpoint copied into it |
| `String::push_socket_addr`, `FixedText<64>::push_socket_addr` | 1,061, 521 | the address writer, one copy for each sink |
| `push_ipv4::<String>`, `push_ipv4::<FixedText<64>>` | 728, 245 | the same, for an IPv4 address |
| `PicoSessionExt` drop glue | 803 | the hub and its watch let go of at a close |
| `face_link_at`, `read_direct` | 799, +729 | the walk of the rows that stand; the departure read at a look |
| `PicoEndpoint::read`, `write_text` (two) | 612, 743 + 145 | the group's text written at the open |
| the doors (`z_info_*`, the declare and take functions, the closures) | about 5,500 | as zenoh-pico's own doors |

The explain document of the whole case (`explain-pico-api-coop-nostd.json`) splits the large ones:
`deliver::{closure#0}` sessions 5,325, driver 1,099, language 309; `drive_link` sessions 5,054,
driver 2,104, language 888, transport 697; `FaceLinkRow::clone` sessions 2,180, language 1,459
(`heapless::vec`); `link_of_row` language 1,108 (`text_out`, `heapless::vec`), doors 976, sessions
961.

### 2.2 Scouting

| body | bytes | what it is |
|------|------:|------------|
| `z_scout` | 3,031 | the config read, the scout's snapshots resolved as an open resolves them, the window run and its callback |
| `scout::window_hellos` | 2,787 | the window: the members, the wait, the machine's host |
| the scouting machine (SCE) | about 2,200 | `lend_event` 594, `execute_transition_content` 474, `process_event` 257, `bind_queued` 206, `run_turn` 160 and the rest: one machine for both engines (SCE's rule, not stepped) |
| `core::net::parser` | 2,035 | `read_ipv4_addr` 978, `read_number::<u16>` 588, `read_ipv6_addr::read_groups` 469: the multicast locator read by `SocketAddr`'s `FromStr` |
| `z_hello_clone` | 1,727 | a kept hello copied into its pool slot (`KeptHello::write_at`) |
| `ScoutConfig::read` | 1,337 | the scout's four keys, `what` and the budget each read by its own `str::parse` |
| `session::open_request` | +1,276 | the open that scouts for a router when its config names none |
| `HelloTable::stage`, `HelloRow::to_hello` | 1,220, 838 | a Hello's row and the hello lent from it |
| `parse_multicast_locator` | 987 | `SocketAddr::from_str` inlined |
| `FirstIpv4OfEach::next`, `PosixUdpSocket::bind` | 648, 483 | the window's interfaces and its ask sockets |

## 3. The causes, read in the code

1. **An address is written by a copy of its writer for each sink.** `TextOut::push_ip` and
   `push_socket_addr` are default methods that compose the address through the sink's own
   `push_str` and `push_u64` (`crates/wz-session-core/src/text_out.rs`), so each sink an image
   writes an address to carries the composer: the door writes a link's ends into a
   `FixedText<64>` and, past the bound, a `String` (`ConnText::written`), so both copies are
   linked, 2,555 bytes. `ipv6_text`, `decimal` and `hexadecimal` are already one body for every
   sink; the composer around them is not.
2. **A row's text is cloned a byte at a time.** `RowTextOf::Inline` holds a `heapless::String`,
   whose `Clone` pushes each byte (`heapless-0.8.0/src/vec.rs` @ `pub(crate) fn clone(&self) -> Self`),
   and a `FaceLinkRow` holds up to six texts (`LentEnd::Named` twice, `RowEnds::Member`'s
   `src`, `RowEnds::Written` twice, `group_endpoint`): its clone is 3,701 bytes, and every row
   built copies its texts in by `heapless::String::try_from`. zenoh-pico's peer holds its two
   strings by pointer (`_z_string_t`).
3. **A face's row is held twice and moved whole.** The cooperative face keeps the row it came up
   with in its facts (`UpFacts::row`) and, once it goes, a clone of it in its untold departure
   (`Untold<FaceLinkRow>::went`); an arrival taken out while the departure is untold clones that
   (`Untold::take_first`). Each row is some 360 bytes (an estimate from the types: two ends of
   `RowText` of 64 bytes, the group's endpoint of 96), handed out by value through four calls
   (`take_first_untold`, `take_face_change`, `next_face_change`, `FacePlane::take_next`).
4. **A group's texts are copied into every member's row.** `FaceLinkRow::of_group_member`
   copies the group's locator (`RowEnds::Member::src`) and the endpoint it was joined by
   (`group_endpoint`) into each row it makes, though both are the group's facts for the session's
   life; the pico door already reads the group's text from the hub (`GroupText`, `feat-conn-scout.md`
   CN2) and the row's endpoint only to tell a raweth group.
5. **The scout reads its group by a second reader of address text.** `parse_multicast_locator`
   reads the address with `SocketAddr::from_str`, `core::net`'s parser for both families and every
   radix, while the image's locators are read by `wz_runtime_coop::locator_text`'s own readers
   (which the runtime holds and the session core, where the scout's window is, cannot reach); a
   group's `#iface=` is read by `core::net` too (`wz_runtime_posix::multicast`). That is
   `lang-rt.md` L2.
6. **The scout's config numbers are read by a copy of the integer reader for each width**
   (`ScoutConfig::read`: `parse::<u8>` and `parse::<u64>`), and an owned hello is copied by a
   copy of its own (`z_hello_clone`, `feat-conn-scout.md` section 8, SC7).

## 4. The structure

- One composer of address text, out of line, into a buffer of the longest socket address; every
  sink's `push_ip` and `push_socket_addr` is one write of its text. A sink too short for the
  address takes none of it (a fixed sink's contract: what it holds is a prefix of the document).
- A row of a face holds plain values: its inline texts are bytes and a length (`InlineText<N>`,
  `Copy`), so a row is copied by copying its bytes and dropped with nothing to free but a text
  past its bound, which only a heap engine's row reaches.
- One reader of address text, in the session core beside `locator_grammar`
  (`wz_session_core::address_text`): socket addresses of either family, a port and a bare
  address, as `core::net` reads each; the runtime's locators, the scout's group and a group's
  `#iface=` read through it, and `core::net`'s parser is linked by none of them.
- One row a face (open, section 6): a place's untold changes are stamps, and the face keeps the
  one row it came up with until its departure is told (I2 of `feat-conn-scout.md` section 8 makes
  that row the departure's too); a group's member row holds its member once.
- A group's texts held by the group: a member's row counts the group's one endpoint
  (`GroupEndpoint`), and the door that writes a member's link reads the group's text where the
  group keeps it.

## 5. Steps

| step | structure | state |
|------|-----------|-------|
| TE1 | one composer of address text (`address_text`, out of line); a sink's `push_ip` and `push_socket_addr` push its text once; a fixed sink too short for an address holds none of it | landed |
| TE2 | a row's inline text a `Copy` value of bytes and a length (`InlineText<N>`) | landed |
| TE3 | one reader of address text, `wz_session_core::address_text`, for the runtime's locators and the scout's group (`lang-rt.md` L2, `feat-conn-scout.md` SC6) | landed |
| TE3b | `read_port` and `Text::port` `#[inline]`, so the dialler's crate compiles the port's rule where it reads it, as before TE3 moved the reader into another crate | landed |
| TE4 | a group's `#iface=` read by the same reader | landed |
| TE4b | each rule of the address grammar one body (`ipv4_address`, `ipv6_groups`, `ipv6_address` `#[inline(never)]`), so TE4's readers are calls of what the client links | landed |
| TE4c | a group endpoint's group, `join=` and `bind=` read by `address_text` (`group_locator`), so `core::net`'s parser keeps no caller | landed |
| TE5 | one row a face, a place's untold changes as stamps | landed and reverted (section 6) |
| TE6 | a group's endpoint held by the group and counted by each member's row (`GroupEndpoint`) | landed |
| TE7 | the scout config's numbers through one out-of-line reader (`config_number`) | landed |
| TE8 | `text_out::SliceText` (`FixedText`'s contract over lent bytes) and the door's link end written through it at its length | landed |
| TE9 | the open's group text through the open's one reading of an endpoint | open (section 6) |

## 6. Open, and the reasons of two landed shapes

**TE5, one row a face** was landed and is reverted: the round it landed in grew the connectivity
step's sessions area by more than the step's whole excess (+3,775 against +2,228), and TE5 is the
one step of that round whose code lies wholly in that area; no one body of it explains the bytes by
reading, so it was reverted rather than repaired by guessing at the inlining. Its design (a place's untold changes as stamps, the
face keeping the one row it came up with until its departure is told) stays sound and saves a row
of RAM a face; it is for a lane that measures each step's inlining in the engine as it lands it.

**TE6, a group's texts held by the group**, landed. `RowEnds::Member` held the
group's locator and the row held the endpoint the group was joined by, copied into every member's
row. The first design named the group by its index and had the readers ask the engine for its texts
(`SessionEngine::group_texts(index)`). That premise does not hold for one of the readers: the
port's watcher of snapshots made of rows (then `wz_capi_port::face_rows::snapshots_of_rows`, the
`Gathering`; now the cooperative engine's `SnapshotsOfRows` over `RowGathering`) is a sink of the face plane, told `(kind, &NumberedRow)` with no lock held and with
no reach of the engine, and a gathering that held the engine would close a cycle (the engine
holds the plane, the plane its sinks, the sink the engine). Its row must carry what it reads.
The sound shape is a pointer, not an index: the group's texts (its locator and its endpoint,
`GroupLabel` in the cooperative engine, fixed for the session's life) are placed once where the
group is joined, and a member's row holds a counted handle to them (`FaceLinkRow::group`, which
replaces `group_endpoint` and `RowEnds::Member::src`); `write_src`, `write_dst` and
`LinkSnapshot::of_row` read through it, a row of a snapshot engine holds its own, and copying a
row is a count. The group's two texts are one: the locator is the endpoint without its
metadata and config, as `LinkSnapshot::of_row` and the cooperative engine's `GroupLabel` read it,
so the handle counts the endpoint alone (`GroupEndpoint`, an `Arc<str>`) and `locator()` is the
one reader of the locator. The port's watcher reads through `LinkSnapshot::of_row` and the pico
door through the row, so capi-port's code is unchanged.

The count needs pointer-width atomics, and every target that builds a row has them: the row's
module (`wz_session_core::face`, and `face_plane` with it) is built only under
`#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]` and already counts its watchers with
`Arc`. So the counted handle is a plain `Arc` on x86_64, aarch64, the Cortex-M3 and later
(`thumbv7m`, `thumbv7em`, `thumbv8m`) and `riscv32imac`; a target without pointer-width
atomics (`thumbv6m-none-eabi`, which the no-allocator gate builds, or `riscv32imc`) builds no row
and no connectivity plane. A fallback for those targets (a row that holds the endpoint's text by
value) would be an arm that no build compiles, so none is written; if the module is ever built
there, its gate is what has to move, and the fallback with it.

**TE9, the open's group text through the open's reading.** `GroupText::of` writes the group's
text by `PicoEndpoint::read` and `write_text("")` through `text_len` and `text`, so
`write_text`, generic over its `put`, has three copies in a build with `connectivity` (the
open's `kept_text`, `text_len`, `text`) and one in the client. One body is `write_text` taking
`&mut dyn FnMut(&str)`; that makes the client's one copy a call through a pointer, some +30 to
+60 bytes in the client, which the rule that no case grows refuses. The client-neutral shape: the
group's text written by the open's own `kept_text` (one closure type, one `write_text`), with
the separator a parameter of it and the group's bound its `kept` buffer's (a group text is held
to `GROUP_ROW_LEN`, past `MAX_LOCATOR_LEN`), so `kept_text` is generic over that buffer's bound
alone. Not landed: the bound of the buffer is the open's lane's (`open-next`) to move.

## 7. Not stepped, and why

- The scouting machine (SCE): one machine for both engines, generated; its host's bodies are
  SCE's rule (`feat-conn-scout.md` section 2).
- `z_scout`'s snapshot resolution (`resolve_snapshots`) is the open's, shared with `z_open`.
- The door bodies (`z_info_*`, the declare and take functions, the closures, about 5,500 bytes)
  are zenoh-pico's doors' own order (its doors area is +10,316).
- `lang-rt.md`'s L2 (TE3 and TE4) and the first half of its L3 (TE1) are landed by this lane; L3's
  second half (`FixedText<N>` writing through one body over its bytes, length and count) is left
  to that note, which can now write `FixedText<N>`'s `write_str` as `SliceText`'s over its array
  (TE8).
- What is left of the excess is read by `ext-connectivity.md` section 1; most of it is the
  cooperative engine's hand-out and rows and the open's group text (TE9), and of scouting the
  window, the machine and the doors.
