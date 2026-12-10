# The API twin's edge planes: connectivity and scouting at zenoh-pico's order of cost (twin-edge)

Status: the lane's design, with the steps it lands recorded in section 7. Nothing here was built,
run or measured by this lane: every figure is **read** from the main session's per-feature report
of `pico-api-coop-nostd` on the integration tip `cd4e64b41a` (section 1), from the symbol tables
of the libraries that report built for each of its steps (section 2), or an **estimate**, labelled
so with its basis. The main session measures each step against `cd4e64b41a` with
`size_ledger_gate.py --per-feature`; a step that does not shrink is reverted.

The lane follows `feat-conn-scout.md` (the planes' structure: the hand-out, the hub, the window's
sockets) and takes over two steps of `docs/size/win-budget/lang-rt.md` that are this plane's text: L3's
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
| TE5 | `refactor(capi-coop)`: one row a face; `face_plane::Untold` holds two stamps (section 6) | connectivity -1,000 to -2,000 code (`note_went`'s clone, `take_first`'s, the moves of `Option<(u64, FaceLinkRow)>`, one `Untold` for two); RAM one row (some 360 bytes) a face place and a member a member row; client 0 (no step of it is built without `connectivity`) | `told::face_told_tests::a_departure_is_told_by_the_row_the_face_came_up_with`, `an_arrival_and_a_departure_untold_together_are_told_by_one_row`, `a_loss_no_watcher_hears_lets_the_row_go`, `a_departed_place_is_spent_once_its_departure_is_told`; `group::told_tests::a_member_that_came_and_went_untold_is_told_by_its_row`; `face_plane`'s place tests over stamps |
| TE6 | `refactor(session-core)`: a group's endpoint held by the group and counted by each member's row (`GroupEndpoint`, section 6) | connectivity -800 to -1,500 code (`of_group_member`'s two text copies and a row clone's copy of the endpoint become a count); RAM every row's `GroupRowText` (some `GROUP_ROW_LEN` + 16 bytes) down to 16 | `face::tests::a_members_row_counts_the_endpoint_its_group_holds` (red where a member's row copies the group's endpoint, or the locator reads past a `?` or a `#`) |
| TE4b | `refactor(session-core)`: each rule of the address grammar out of line (`ipv4_address`, `ipv6_groups`, `ipv6_address`) | multicast-transport: the readers TE4 put at three `#iface=` sites become calls of the bodies the client already links; client 0 to -300 (one copy of `ipv4_address` and of `ipv6_groups` where each was inlined twice, against a call of `ipv6_address`, some +15, where it was inlined once) | the readers' differential tests (TE3's) unchanged |
| TE4c | `refactor(session-core)`: a group endpoint's group, `join=` and `bind=` read by `address_text` (`group_locator`) | multicast-transport -2,000 to -2,400 (`core::net`'s parser keeps no caller in the step); scout, connectivity and client 0 | `group_locator::tests::the_group_and_its_joins_are_read_as_core_reads_them` (red where the group reader takes a leading-zero octet or an empty scope, or refuses a scope or a zero-led port) |
| TE8 | `refactor(session-core)` + `refactor(capi-pico)`: `text_out::SliceText` (`FixedText`'s contract over lent bytes, one body for every length) and `ConnText::written` through it, both passes, the second into an allocation of the length the first counted | connectivity -400 to -1,000 (the door's `dyn TextOut` vtables of `FixedText<64>` and `String` and `String`'s growth, against `SliceText`'s `write_str` and the `TextOut` methods the row's ends reach, called statically); client 0 | `text_out::tests::a_text_over_lent_bytes_holds_what_fits_and_counts_what_does_not`, `a_text_over_lent_bytes_writes_as_a_fixed_sink_does`; `connectivity::told_tests::an_end_at_or_past_the_bound_is_held_whole` and the long pipe end of `a_links_ends_are_written_where_they_are_handed_out` |
| TE9 | the open's `GroupText` through the open's one reading of an endpoint (section 6) | connectivity -600 to -900; client must stay 0 | designed, not landed |
| TE7 | `refactor(capi-pico)`: the scout config's numbers through one out-of-line reader (`config_number`), `what` the number when it fits a byte | scout -300 to -600 (one of the two integer readers inlined into `ScoutConfig::read`, 1,337), and the same in the open that scouts | `scout::tests::a_scout_mask_is_its_number_when_it_fits_a_byte` (red where a mask past a byte is cut to its low byte); the trim test unchanged |

Order: TE1 to TE4 are form only and independent; TE5 before TE6 (both change the cooperative
engine's rows); TE7 independent; TE4b and TE4c repay what the main session measured of TE4
(section 7.1); TE8 and TE9 are the door's and the open's text, independent of the rest.

## 6. Designed, not landed

**TE5, one row a face** was landed and is reverted (section 7.2): the round it landed in grew the
connectivity step's sessions area by more than the step's whole growth, and TE5 is the one step of
that round whose code lies wholly in that area. Its design (a place's untold changes as stamps, the
face keeping the one row it came up with until its departure is told) stays sound and saves a row
of RAM a face; it is for a lane that measures each step's inlining in the engine as it lands it.

**TE6, a group's texts held by the group**, landed (section 7). `RowEnds::Member` held the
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

## 7. Where the steps stand

| step | commit | what was done | what its tests hold |
|------|--------|---------------|---------------------|
| TE1 | `refactor(session-core): Compose an address's text in one body` | as planned: `address_text` (out of line) writes an address, with its port, scope and brackets when it is a socket address's, at the front of a `[u8; SOCKET_ADDR_TEXT_LEN]` through `put_ascii`, `put_ipv4` and `put_decimal` over `decimal` and `ipv6_text`; `TextOut::push_ip` and `push_socket_addr` each push its text once, so a sink's copy of either is a call; the generic `push_ipv4` is gone. A fixed sink too short for an address now holds none of it, where it held the pieces that fit; `finish` and the count it reports are unchanged | `an_address_is_written_whole_or_not_at_all` (a `FixedText<8>` after `udp/` keeps `udp/` and counts the whole locator; red where the address is composed through the sink a piece at a time), `every_sink_writes_an_address_as_the_formatter_does` (a `String` and a `FixedText` write a scoped IPv6, an IPv4-mapped and an IPv4 end, with and without the port, as `Display` does); the formatter tests unchanged |
| TE2 | `refactor(session-core): Hold a row's inline text as bytes and a length` | as planned: `InlineText<N>` (`Copy`: a length word and `N` bytes, the layout of the `heapless::String<N>` it replaces), read and compared by its text and printed as it; `RowTextOf::Inline` holds it and `RowTextOf::of` copies a text that fits into it. `FaceEventKind` takes back its doc line, which sat on `RowTextOf` | `a_text_held_in_place_is_copied_and_compared_by_its_text` (every length up to the bound, the empty text included, reads back from a copy equal to it; two texts that read apart are unequal; a text past the bound is not held); the row tests unchanged |
| TE3 | `refactor(session-core): Read every address text by one reader` | as planned: `wz_session_core::address_text` holds the readers moved from `wz_runtime_coop::locator_text` (`read_socket_addr_v4`, `read_socket_addr_v6`, the IPv6 and IPv4 address readers, the cursor and its number and port readers) and answers a socket address of either family by its bracket (`read_socket_addr`), a port (`read_port`) and a bare address (`read_ipv4_addr`, `read_ipv6_addr`, `read_ip_addr`); `locator_text` reads its addresses and ports through it, and `parse_multicast_locator` its group. This is `lang-rt.md` L2, and `feat-conn-scout.md`'s SC6 | `the_readers_of_either_family_read_what_core_reads` (each reader against `core::net`'s `FromStr` over both families' shapes); the moved differential tests and the octet test unchanged in what they assert; `the_multicast_locator_grammar_is_exact` now with a scoped group, a config part and a leading zero, each answered as `SocketAddr`'s reader answers it |
| TE4 | `refactor(runtime-posix): Read a group's iface address by the one reader` | as planned: `iface_selector_v4`, `iface_selector_v6` and `fill_unspecified` read an `#iface=` that is an address through `read_ipv4_addr`, `read_ipv6_addr` and `read_ip_addr` | the bare readers' differential test (TE3's); the group plan's tests unchanged |
| TE7 | `refactor(capi-pico): Read a scout config's numbers by one reader` | as planned: `config_number` (out of line) reads both numeric keys as `u64`, `what` taken when it fits a byte | `a_scout_mask_is_its_number_when_it_fits_a_byte` (leading zeros and a `+` taken, 255 read, 256, `-1` and the empty value leave the default) |
| TE5 | `refactor(capi-coop): Hold one row a face and its changes as stamps` | as designed: `face_plane::Untold` holds the stamps of its arrival and departure alone, `take_first` answers the change's `FaceEventKind` and `announced` an `Announced` with no row (`AsItWent` in place of `As(row)`), and `UntoldChange` is gone; the cooperative face's three `connectivity` fields are one, `told::FaceTold` (the row it came up with, its `Untold`, `departed`), whose row is moved out of what the link says at bring-up (`CameUp`, so `UpFacts` holds no row), kept past the facts while the departure is untold, cloned for an arrival and taken out for the departure; a loss no watcher hears lets the row go with the facts, as before; a group's `MemberRow` tells both changes by the member it keeps | the four `face_told_tests` (a departure told by the row the face came up with, both changes untold told by one row, a loss heard by none, a departed place spent only once told); the moved row tests (`only_a_row_that_names_its_link_stands`, `a_snapshot_from_the_facts_keeps_what_the_link_said_beyond_its_row`) now over `FaceTold`; `a_member_that_came_and_went_untold_is_told_by_its_row`; `face_plane`'s place tests over stamps (`a_place_tells_its_arrival_before_its_departure`) |
| (lint) | `test(session-core): Write the separator of an address test as a char` | TE1's `every_sink_writes_an_address_as_the_formatter_does` pushed `" "` onto a `String` (clippy `single_char_add_str`, red under `-D warnings` and in the nondefault `heap` set) | the test unchanged in what it asserts |
| TE4b | `refactor(session-core): Read each rule of address text in one body` | `ipv4_address`, `ipv6_groups`, `ipv6_address` `#[inline(never)]`, as `Text::number` is | the differential tests unchanged |
| TE4c | `refactor(session-core): Read a group endpoint's addresses by one reader` | `parse_group_locator` reads the group by `read_socket_addr`, a `join=` by `read_ip_addr`, a `bind=` by `read_socket_addr`; `core::str::FromStr` is no longer imported there | `the_group_and_its_joins_are_read_as_core_reads_them` |
| TE8 | `refactor(session-core): Write text into lent bytes through one sink`, `refactor(capi-pico): Write a link end past the bound at its length` | `SliceText` (bytes lent and a count; `finish` answers `Ok` only with nothing refused; out-of-line `write_str` that writes nothing past a refusal); `ConnText::written` takes `impl Fn(&mut SliceText<'_>)`, writes into `[u8; MAX_LOCATOR_LEN]` and, past it, into `vec![0; needed]` boxed, handed over as the allocation; the door links no `dyn TextOut` for its ends | `a_text_over_lent_bytes_holds_what_fits_and_counts_what_does_not`, `a_text_over_lent_bytes_writes_as_a_fixed_sink_does`, `an_end_at_or_past_the_bound_is_held_whole` |
| (revert) | `refactor(capi-coop): Revert one row a face, which grew connectivity` | `git revert` of TE5 (section 7.2): the face keeps its row in its facts and its departure's, `face_plane::Untold<T>` holds the row a departure went as | the tests TE5 changed, back as they were before it |
| TE3b | `refactor(session-core): Inline a dialler's port reader into its caller` | `read_port` and `Text::port` `#[inline]`: the dialler's crate compiles the port's rule where it reads a host's port, as it did while the reader was its own (section 7.2) | the readers' differential tests unchanged; nothing else is read differently |
| TE6 | `refactor(session-core): Count a group's endpoint in its members' rows` | `GroupEndpoint` (an `Arc<str>` of the endpoint the group was joined by; `locator()` the endpoint up to `#` or `?`); `FaceLinkRow::group` counts it, in place of `group_endpoint: Option<GroupRowText>`; `RowEnds::Member` holds the member's address alone, its `src` written from the locator; `of_group_member(member, group, is_shm)` takes the group's handle; `LinkSnapshot::of_row` reads the locator by `locator()`; the cooperative engine's `GroupLabel` holds the one endpoint where it held two `String`s; a snapshot engine's row (`of_snapshot`) holds its own | `a_members_row_counts_the_endpoint_its_group_holds` (two members' rows and a copy of one point at the group's one text, its count is four and then one once they go, and the locator stops at a `?` and a `#`; red where a row copies the endpoint); `a_group_members_row_is_the_row_of_its_snapshot_held_in_place` with the group read off the row equal to the snapshot's; `walking_a_groups_members_a_row_at_a_time_allocates_nothing` (capi-coop) still at no allocation with the count; `a_members_link_starts_at_the_text_the_open_wrote` (capi-pico) over the counted group |

### 7.1 What the main session measured of TE1 to TE4 and TE7, and what repays it

`size_ledger_gate.py --per-feature` at `441f2fb7f9` against `cd4e64b41a`: the API twin
658,075 to 656,209 (-1,866); the excess over zenoh-pico of `connectivity` 25,912 to 23,902, of
`scout` 16,821 to 15,259, of `peer` 39,060 to 37,709; but `multicast-transport` 97,682 to
101,140 (+3,458) and the client 182,670 to 182,688 (+18). Read in the code, not measured:

- `multicast-transport`: TE4 put `read_ipv4_addr`, `read_ipv6_addr` and `read_ip_addr` at three
  `#iface=` sites (`iface_selector_v4`, `iface_selector_v6`, `fill_unspecified`), each a reader
  whose grammar rules were free to be inlined, while `core::net`'s parser stayed linked by the
  step's own reader of a group endpoint (`group_locator::parse_group_locator`:
  `SocketAddr::from_str` for the group and `bind=`, `IpAddr::from_str` for `join=`), which TE4's
  reading missed. So the step carried the new readers beside the old parser. TE4c gives the parser
  no caller left in the step; TE4b makes every reader a call of one body of each rule.
- The client's +18: TE3 moved `locator_text`'s readers into another crate as public functions
  (`read_port` a wrapper of `Text::port`), where the dialler's private ones were; the bytes are
  the inlining that move changed, not a new body. TE4b is expected to take it back (one copy of
  `ipv4_address` and of `ipv6_groups`), less a call of `ipv6_address` where it had one caller.


### 7.2 What the main session measured of round two, and what repays it

`size_ledger_gate.py --per-feature` at `1959a4de58` against main `7dad16d25`: the API twin
656,164 (-1,911); `multicast-transport`'s +3,458 gone (TE4b, TE4c); the client 182,688 (+18, as in
round one); the excess of `connectivity` 26,130, up from round one's 23,902, its sessions area
+20,410 against +16,635. Read in the code, not measured:

- `connectivity`: TE5 is the one step of the round whose code lies wholly in the sessions area (the
  cooperative engine's face places, `face_plane`), and that area rose by more than the step's whole
  excess (+3,775 against +2,228); TE8's bodies are the door's and `text_out`'s (doors, language),
  which fell. No one body of TE5 explains the bytes by reading: it has two clone sites of a row
  fewer than before it and one row a face less. The bytes are where the engine's large bodies
  inline what changed shape, which reading alone cannot place. TE5 is reverted, as the rule asks of
  a step that does not shrink, rather than repaired by guessing at the inlining.
- The client's +18: the base client reads one port and no address (its dial resolves the host: the
  base build's `Text::number` has one call site, in `read_dial_host`), so the bytes are the port's.
  TE3 made `read_port` a public function of another crate over `Text::port`, which the dialler's
  crate could no longer inline before the link, where its own private reader was; TE3b marks both
  `#[inline]`, so the dialler's crate compiles them as it did. TE4b's out-of-line rules are not on
  the client's path.

## 8. Not stepped, and why

- The scouting machine (SCE): one machine for both engines, generated; its host's bodies are
  SCE's rule (`feat-conn-scout.md` section 2).
- `z_scout`'s snapshot resolution (`resolve_snapshots`) is the open's, shared with `z_open`.
- The door bodies (`z_info_*`, the declare and take functions, the closures, about 5,500 bytes)
  are zenoh-pico's doors' own order (its doors area is +10,316).
- `lang-rt.md`'s L2 (TE3 and TE4) and the first half of its L3 (TE1) are landed by this lane; L3's
  second half (`FixedText<N>` writing through one body over its bytes, length and count) is left
  to that note, which can now write `FixedText<N>`'s `write_str` as `SliceText`'s over its array
  (TE8).
- What is left of the excess: connectivity 26,130 over zenoh-pico as measured at `1959a4de58`,
  less TE5's revert (back to round one's 23,902 less what TE8 took), less TE6 by section 5's
  estimate (-800 to -1,500), most of what stays the cooperative engine's hand-out and rows and the
  open's group text (TE9, section 6); scouting 15,259 as measured, most of it the window, the
  machine and the doors.
