# The API twin's edge planes: connectivity and scouting at zenoh-pico's order of cost (twin-edge)

Status: the lane's design, with the steps it lands recorded in section 7. Nothing here was built,
run or measured by this lane: every figure is **read** from the main session's per-feature report
of `pico-api-coop-nostd` on the integration tip `cd4e64b41a` (section 1), from the symbol tables
of the libraries that report built for each of its steps (section 2), or an **estimate**, labelled
so with its basis. The main session measures each step against `cd4e64b41a` with
`size_ledger_gate.py --per-feature`; a step that does not shrink is reverted.

The lane follows `feat-conn-scout.md` (the planes' structure: the hand-out, the hub, the window's
sockets) and takes over two steps of `docs/win-budget/lang-rt.md` that are this plane's text: L3's
address composer and L2's one reader of address text.

## 1. The reading

`size_ledger_gate.py --per-feature pico-api-coop-nostd` on `cd4e64b41a`, from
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

Read off the step libraries the report built (`shipped/pico-client-coop-nostd+<n>/`), `nm -S` of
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
- One row a face (designed, section 6): a place's untold changes are stamps, and the face keeps the
  one row it came up with until its departure is told (I2 of `feat-conn-scout.md` section 8 makes
  that row the departure's too); a group's member row holds its member once.
- A group's texts held by the group (designed, section 6): a member's row names its group, and the
  door that writes a member's link reads the group's text where the group keeps it.

## 5. Steps

Each leaves the bytes and the receive instructions of `pico-client-coop-nostd` unchanged where it
says so: no step is on a received message's path.

| step | what | expected (estimate, basis) | the test that turns red |
|------|------|----------------------------|-------------------------|
| TE1 | `refactor(session-core)`: one composer of address text (`address_text`, out of line, `[u8; SOCKET_ADDR_TEXT_LEN]`), `push_ip` and `push_socket_addr` one `push_str` of its text; `push_ipv4`'s sink copies gone (`lang-rt.md` L3's first half) | connectivity -1,700 to -1,950 (the four sink copies, 2,555, against one composer of 450 to 650 and four bodies of a call); scout 0; client 0 | `text_out::tests::an_address_is_written_whole_or_not_at_all` (red where an address is composed through the sink a piece at a time: the refused sink keeps the octets that fit), `every_sink_writes_an_address_as_the_formatter_does`; the formatter tests unchanged |
| TE2 | `refactor(session-core)`: a row's inline text a `Copy` value of bytes and a length (`InlineText<N>`), not a `heapless::String` | connectivity -2,000 to -3,000 (`FaceLinkRow::clone` 3,701 to some 900 to 1,400, the byte copies of `of_group_member` and of each row built); RAM unchanged (the same length word and bytes) | `face::tests::a_text_held_in_place_is_copied_and_compared_by_its_text` (red where a text reads or compares by bytes past its length, or holds a text past its bound); the row tests unchanged |
| TE3 | `refactor(session-core)`: one reader of address text, `wz_session_core::address_text`, moved from `wz_runtime_coop::locator_text` with its differential tests; the runtime's locators and the scout's multicast locator read through it (`lang-rt.md` L2, the scout's half) | scout -1,700 to -2,100 (`core::net`'s 2,035 and `parse_multicast_locator`'s 987 down to about 170, against the moved readers the client does not link, some 1,000); the full case's `core::net` parser stays until TE4 | `address_text::tests::the_readers_of_either_family_read_what_core_reads` and the moved `the_ipv4_reader_reads_what_core_reads`, `the_ipv6_reader_reads_what_core_reads`, `the_octet_reader_takes_four_octets_and_refuses_a_fifth`; `scouting_host::tests::the_multicast_locator_grammar_is_exact` with a scope, a config part and a leading zero; the dial tests unchanged |
| TE4 | `refactor(runtime-posix)`: a group's `#iface=` read by the same reader (`read_ipv4_addr`, `read_ipv6_addr`, `read_ip_addr`) | multicast-transport -2,000 to -2,400 (`core::net`'s parser, 2,356 in the full case, once no caller is left), less where another caller keeps it | `address_text`'s bare readers against `core::net` (the same test); the group plan's tests unchanged |
| TE5 | one row a face (section 6) | connectivity -1,000 to -2,000 code; RAM one row (some 360 bytes) a face place and a member a member row | designed, not landed |
| TE6 | a group's texts held by the group (section 6) | connectivity -800 to -1,500 code; RAM some 170 bytes a member row | designed, not landed |
| TE7 | the scout config's numbers through one out-of-line reader | scout -400 to -700 (one of the two inlined integer readers of `ScoutConfig::read`) | not landed |

Order: TE1 to TE4 are form only and independent; TE5 before TE6 (both change the cooperative
engine's rows); TE7 independent.

## 6. Designed, not landed

**TE5, one row a face.** `face_plane::Untold<T>` holds the row a departure went as beside its
stamp, so that a departure is told after the face's facts went. Under I2 (a place is not reused
until its departure is told) the place's face is the one its untold changes are of, so the row
need be held once, by the place: `Untold` holds two stamps (`came`, `went`), the cooperative
face holds its row (`Face::row`, moved out of `UpFacts` as it comes up and kept until its
departure is told, through the `departed` mark), and the hand-out reads the row where the face
keeps it (`Announced::As` and `UntoldChange::Came`/`Went` carry no row). A group's member row
holds its member once in the same way. What it takes out: `note_went`'s clone, `take_first`'s
clone, a row of some 360 bytes a face place, and the moves of an `Option<(u64, FaceLinkRow)>`
inside `Untold`. Its tests: `face_plane`'s place tests over stamps, and the cooperative engine's
`told` tests reading the row a departure is told by (red where a departure is told by another row
than the one the face came up with).

**TE6, a group's texts held by the group.** `RowEnds::Member` holds the group's locator and the
row holds the endpoint the group was joined by, copied into every member's row. A member's row
names its group (its index among the session's groups, which a rejoin keeps, `keep_untold_of`)
and the readers that write a member's link read the group's texts where the group keeps them: the
pico door from its hub (`GroupText`, as it does now), `LinkSnapshot::of_row` and the port's
snapshot gathering from the engine (`SessionEngine::group_texts(index)`, a new answer). It changes
`FaceLinkRow`'s readers in four crates, so it waits for TE5.

## 7. Where the steps stand

| step | commit | what was done | what its tests hold |
|------|--------|---------------|---------------------|

## 8. Not stepped, and why

- The scouting machine (SCE): one machine for both engines, generated; its host's bodies are
  SCE's rule (`feat-conn-scout.md` section 2).
- `z_scout`'s snapshot resolution (`resolve_snapshots`) is the open's, shared with `z_open`.
- The door bodies (`z_info_*`, the declare and take functions, the closures, about 5,500 bytes)
  are zenoh-pico's doors' own order (its doors area is +10,316).
