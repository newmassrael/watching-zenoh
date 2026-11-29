# The connectivity step at zenoh-pico's increment (ext-connectivity)

Status: the lane's design and its steps, written before its code. Nothing here was built, run or
measured by this lane: every figure is **read** from the main session's per-feature reports of
`pico-api-coop-nostd` and the step libraries they kept (`nm -S` of `+10` against `+11`,
`advanced` against `connectivity`), or an **estimate**, labelled so with its basis. The main
session measures each step; a step that does not shrink is reverted. It follows `twin-edge.md`
(TE1 to TE8, the address writer, the row's texts, the group's endpoint, the door's sink) and
`twin-budget.md` section 3.0 (the owner's structure: one session whose faces are rows, the kind
as data, doors as a thin boundary).

## 1. The reading

| reading | wz | zenoh-pico | wz - pico | areas, wz - pico |
|---|---:|---:|---:|---|
| the brief's (`twin-budget.md` 2.2) | +43,290 | +17,378 | +25,912 | sessions +14,715, language +6,729, driver +4,435, doors +2,385, codec +6, transport -2,358 |
| a later one (2026-11-28, the step libraries with TE1, TE2, TE6, TE8) | +38,529 | +17,378 | +21,151 | sessions +15,788, driver +4,006, doors +2,535, language +1,184, codec +9, transport -2,371 |
| main's integration tip (2026-11-29, the lane's base) | +36,615 | +17,378 | +19,237 | sessions +16,195, driver +3,924, language +1,147 (the three largest) |

zenoh-pico's step is doors +10,316, language +3,330, transport +2,994, sessions +582: its doors
and the peer's two strings, written once as the peer is made, and nothing of a session's own.

The brief's language +6,729 is the address writer copied into each sink and a row's texts cloned
a byte at a time (`twin-edge.md` section 3, causes 1 and 2): `String::push_socket_addr` 1,061,
`push_ipv4::<String>` 728, `FixedText<64>::push_socket_addr` 521, `push_ipv4::<FixedText<64>>`
245, `FixedText<64>::write_str` 198, `String::push_str` 106 and `FaceLinkRow::clone`'s
`heapless::vec` 1,459. TE1, TE2 and TE8 took those out (the later reading: none of the seven is
linked; `address_text` 624 and `put_ipv4` 367 write every address once). What is left of the
language excess (+1,184) is the one string the step still builds: the group's text, made at the
open as a `String` (`PicoEndpoint::text`, its growth) and copied into the hub
(`GroupRowText::of`), section 3.1.

## 2. The bodies of the later reading

Function bytes, `+11` less `+10` (sum +39,833):

| body | bytes | area (read) | what it is |
|---|---:|---|---|
| `CoopEngine::drive_link` | +5,821 (to 7,974) | sessions, driver | the face's row built as it comes up (`UpFacts::of_actions` through `FaceLinkRow::each_of_actions`: the face's facts, a clone of them for each link, the first kept) and cloned as it goes (`lose_face_link`) |
| `CoopEngine::deliver::{closure#0}` | +3,851 (to 7,287) | sessions | the hand-out: the lowest stamp over the face places and the group rows, the row taken out and told |
| `z_open` | +2,956 | doors, language | the hub, its watch and the group's text (`GroupText::of`: `PicoEndpoint::read`, `text`, `GroupRowText::of`) |
| `Connectivity::declare` | 2,679 | doors | a listener's place, its row, its history |
| `FaceLinkRow::clone` | 1,832 | sessions | the row's ends and the group's count |
| `text_out::ipv6_text` | 1,610 | language | an IPv6 end (zenoh-pico's own writer is in its +3,330) |
| `poll_groups`, `GroupEvents::event` | +1,434, +1,239 | sessions | a member's change held untold in its row |
| `link_of_row` and its closures | 1,056 + 559 + 526 | doors, language | a link's ends written into the strings handed out |
| `face_link_at` | 1,006 | sessions | the walk of the rows that stand |
| `z_info_transports`, `z_info_links` | 983, 653 | doors | as zenoh-pico's doors |
| `PicoSessionExt` drop glue | 803 | doors | the hub and its watch let go of |
| `Connectivity::fan` | 782 | doors | a change told to each listener of a plane |
| `PicoEndpoint::write_text` (`text`, `text_len`) | 743, 145 | doors | the group's text, a copy of the writer for each closure |
| `address_text`, `PicoEndpoint::read` | 624, 612 | language, doors | the address composer; the group's endpoint read at the open |
| `Registry::let_go` (`remove_face` -518) | +515 | sessions | a departed place let go of once told |
| `kept_text` | -489 | doors | the open's reading, out of line once the group's text is a second caller of the reader |

## 3. The structure, and where the step departs from it

The owner's structure for this plane: a face's link is a row of the one session, its change (came,
went) is data on the row, the listeners are one table, and one writer makes the value a listener
or a snapshot is handed.

### 3.1 The group's text is a fact of the row, not of the hub

A member's row already counts the endpoint its group was joined by (`FaceLinkRow::group`, TE6),
the endpoint the open joined, unchanged (`GroupLabel::of` reads `GroupJoin::endpoint`, the string
`GroupText::of` is made of). The door holds a second form of it: `GroupText`, written at every
open of a session that joins a group, built as a `String` and copied into a `GroupRowText` of
`GROUP_ROW_LEN` bytes the hub holds for the session's life. The structure is one fact read where
it is handed out: `link_of_row` writes zenoh-pico's text of the row's own endpoint, through the one
sink every end goes through (`ConnText::written`, `SliceText`). The open writes nothing, the hub
holds no text, and no `String` is built.

### 3.2 One listener table, the plane as data

The hub holds two arrays of rows (`Table::transports`, `Table::links`), reached by a `match` on
the plane at each of four sites (`rows`, `rows_mut`, `every_row`, `place_listener`'s kind). The
structure is one array of rows, each naming its plane: a fan walks the one array and tells the
rows of its plane, an undeclare and a shutdown walk it whole, an admit takes a free row while the
rows of its plane are below the plane's limit.

### 3.3 A face's row read once, and moved where it goes

The cooperative face keeps one row (one link a face). It is read through the walker made for a
face of several links (`each_of_actions`: `links_of`'s visit of the ends, then a second visit that
clones the face's facts into each row, the first kept), and when the face goes the row is cloned
into the place's untold departure and the facts' own copy is dropped with them a few lines later.
The structure is one reader of the face's row (its facts and its first link's ends, or the face
alone) and a departure that moves the row out of the facts it leaves.

### 3.4 Not this lane's

- The group's members as rows of a second kind, walked apart at each of the hand-out, the standing
  walk, the history and the snapshot (`poll_groups`, `GroupEvents`, `deliver::{closure#0}`'s
  second loop): A of `twin-budget.md`, B2 (twin-sessions). Once a member is a face row, the four
  walks are one.
- One row a face held with its changes as stamps (TE5, B14): reverted as measured larger; it waits
  for B2's face rows.

## 4. Steps

Every step is off the received message's path (no sample, query or reply reaches the hub or a
face's row), so the receive and send Ir of `subprofile` is unchanged, and none is built without
`connectivity`, so `pico-client-coop-nostd` is unchanged (0 B).

| step | what | expected, `pico-api-coop-nostd` (estimate, basis) | the test that turns red |
|---|---|---|---|
| EC1 | `refactor(capi-pico)`: the group's text written at the hand-out from the row's endpoint (3.1); `GroupText`, `PicoEndpoint::text` and `text_len` gone | -900 to -1,700: `write_text`'s `String` and length copies 888 and the `String`'s growth, `GroupRowText::of`, two `GroupText::of` sites in the opens and the hub's text, against one copy of `write_text` over `SliceText` (some 300 to 500); RAM the hub's `GroupRowText` | `told_tests::a_members_link_starts_at_its_groups_text` (red where a member's `src` is read off anything but its row's endpoint, or a unicast row reads a group's); `a_group_endpoint_reads_as_pico_writes_it` over the writer into the sink; `a_groups_text_past_the_bound_is_written_whole` |
| EC2 | `refactor(capi-pico)`: one listener table, each row naming its plane (3.2) | -150 to -400: the two arrays' `from_fn`, the matches of `rows`, `rows_mut` and the chained walk | `tests::a_plane_full_of_listeners_leaves_the_other_its_rows` (red where the one table admits a listener past its plane's limit or refuses one of the other plane), and the two refusal tests unchanged |
| EC3 | `refactor(capi-coop)` + `refactor(session-core)`: a face's row read once (`FaceLinkRow::first_of_actions`), the departure's row moved out of the facts (3.3) | -500 to -1,200: `each_of_actions`'s second visit and its clone of the facts per link in `drive_link`, the clone at the loss | `face::tests::a_faces_first_row_is_its_first_link_counting_every_link` (red where the first row keeps a later link's ends, counts the links only up to the one it keeps, or keeps the face's kind and MTU for a face with no link); the told tests of the cooperative engine unchanged |

Order: independent; EC1 first (the largest and wholly the door's).

## 5. Where the steps stand

On main's integration tip, the sessions area is the step's excess (+16,195 of +19,237): EC3 is the
part of it this lane reaches; the rest is section 3.4's.

| step | commit | what was done |
|---|---|---|
| EC1 | `refactor(capi-pico): Write a member's group text from its row` | `write_group_text` writes zenoh-pico's text of the row's endpoint into the door's sink (`PicoEndpoint::write_text` over `SliceText`); `link_of_row` writes both ends through one closure of `ConnText::written`; `GroupText`, `PicoEndpoint::text` and the opens' group text are gone, `text_len` is the tests' |
| EC2 | `refactor(capi-pico): Hold a hub's listeners in one table` | `Table::rows`, `MAX_TRANSPORT_EVENTS_LISTENERS + MAX_LINK_EVENTS_LISTENERS` rows, each `Entry` naming its plane; `Table::free_row` holds a plane to its limit (`plane_limit`) |
| EC3 | `refactor(capi-coop): Read a face's one row once, move it as it goes` | `FaceLinkRow::first_of_actions` (one walk, `FirstLink`); `UpFacts::of_actions` reads the row by it; `lose_face_link` takes the row out of the facts |
