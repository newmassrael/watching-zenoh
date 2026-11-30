# Edge parity: the jobs outside L3 at zenoh-pico's bytes

Status: design, 2026-11-30, on `def2719abe`. Lane edge-parity of the byte plan for `pico-api-coop-nostd`
(the twin, 582,686 B) under zenoh-pico's 280,287 B. Scope: the six jobs outside the L3 session that no
designed step owns or prices whole: doors, text and interfaces, connectivity, scouting, tasks, system
and lock. Nothing here was built or measured by this lane. Every figure is one of two kinds:
**measured**, read from the size ledger's explain report of the twin at `def2719abe` (owner lines by
job, whole bodies over every area, zenoh-pico `6a881c21dad1` in the same report), or **estimated**,
named as one with its basis beside it.

Inputs: the closure analysis of 2026-11-30 (its job classifier, its one-step-per-body ownership of
every wz body, and its section 3 body lists, reused here unchanged so no body is priced twice), the
designs `u2-doors-as-data.md` (branch u2-doors-1130), `u1-one-session-core.md` (u1-core-1130),
`door-entry.md` (TD4, td4-lock-1130), `u3-closed-link-set.md`, and zenoh-pico's sources at the pin.

## 1. Readings

### 1.1 The six jobs, and who already owns their bytes

A job's figure is owner lines (the bytes of the job's source lines, wherever they were inlined); a
body's figure is whole (its bytes over every area). The middle columns split the job's owner lines by
the step the closure analysis gave the body they lie in; "small bodies" are the lines of bodies under
the report's listing threshold, owned mostly by no step.

| job | wz B | zenoh-pico B | in bodies other steps own (B, by step) | in no step's bodies (B) | small bodies (B) |
|---|---:|---:|---|---:|---:|
| doors | 53,525 | 31,798 | U2 27,262; U6 4,758; U4 2,293; G 1,452; other 417 | 8,950 | 8,454 |
| text and interfaces | 20,022 | 10,041 | U4 1,728; A 1,244; G 934; U1-S1 913; U2 899; U1-P 226; F 33 | 13,960 | 85 |
| connectivity | 8,677 | 5,584 | A 1,336; U1-P 988; G 806; U4 642; U2 40 | 4,283 | 582 |
| scouting | 8,983 | 2,361 | G 7,998; U2 635; H1 318 | 32 | 0 |
| tasks | 26,630 | 10,534 | U1-S1 11,886; TR 5,191; A 1,774; H2 1,287; U6 587; HAND 586; WALK 537; DELIVER 520; E-tell 297; U2 191; F 105 | 215 | 3,359 |
| system and lock | 22,575 | 4,403 | U1-S1 2,893; U4 1,248; DELIVER 1,239; A 1,180; U2 929; U6 758; HAND 554; G 282; U1-P 217; H2 153 | 4,333 | 8,768 |
| **sum** | **140,412** | **64,721** | | | |

The six jobs are +75,691 B over zenoh-pico's. Tasks and scouting are almost wholly inside bodies other
steps own (U1 S1's pump, TR's L2 drive, plan G's scout window), so for them this note sets the ceiling
the owning step must meet and prices what it leaves. Text, connectivity and the system job are mostly
in no step's bodies, and this note designs them.

### 1.2 Where a job's line falls differently in the two images

The bar is one total; a job's figure is the plan's accounting. Four attributions differ by file and
not by work, and they are stated so no step is sent after bytes that are someone else's:

| what | in zenoh-pico | in wz | effect |
|---|---|---|---|
| the link and transport values, `z_info_*`, `z_link_*`, `z_transport_*` and their closures | `api.c`, the doors job: 5,187 B whole in 109 bodies | `wz_capi_pico::connectivity`, the connectivity job | zenoh-pico's doors bar holds about 4,200 B of connectivity work; its connectivity bar does not |
| `z_scout` and the hello doors | `api.c`, doors: `z_scout` 533, the hello and hello-closure doors about 400 | `wz_capi_pico::scout`, scouting | about 930 B of scouting work sits in zenoh-pico's doors bar |
| the sample-miss and extension listener rows (`wz_capi_port::ext_listeners`, 1,644) | `advanced_subscriber.c`, advanced | connectivity (the classifier matches `listeners`) | 1,644 B of the twin's connectivity figure is advanced's (U4) and the port's (U1-P) |
| a lock's take and release at each site | a call, its bytes the caller's (about 200 sites of `_z_mutex_lock` and its wrappers, by a count of the sources) | the in-line take's lines are `wz_host_sync`'s, the system job | a called take still puts a few bytes per site in wz's system job that zenoh-pico puts in every other job |

The like-for-like figures are therefore: connectivity 7,033 against about 9,800, scouting 8,983
against about 3,300, doors about 53,500 against about 26,700. The sum moves by 0. The targets below are
set against zenoh-pico's owner lines, as the plan reads them, and each job notes where the like-for-like
reading differs.

## 2. Doors (53,525 against 31,798)

### 2.1 zenoh-pico's flow

A door of `api.c` checks its arguments, reads the session from the loaned handle, calls one
`_z_*` function of the net layer and maps its result; the values a door hands out (bytes, slices,
strings, encodings) are `_z_*` collection types whose bodies are in `collections/` (bytes.c 3,125,
string.c and string.h 3,667, slice.c 997, arc_slice 1,449, refcount 2,104, all in the collections job),
so the doors job holds the door shells, `serialization.c` (4,886 and its header 457), `encoding.c`
(1,386) and `liveliness.c` (851). The channels (`z_fifo_channel_*`, `z_ring_channel_*`) are inline in
the header and compile into the program; the library carries only `_z_fifo_mt_*` and `_z_ring_mt_*`
(2,818, collections).

### 2.2 wz's doors by family, and a check of U2's families

Each doors line is put in the family of the body it lies in (by the body's name, a door's family; the
small bodies by their owner); zenoh-pico's doors bodies by the same rule, scaled to its owner lines.
The classifier is by name, so each row is within about 300 B.

| family | wz B | zenoh-pico B | U2 step and its range (doors area) | residual after U2, low / high | ratio, low / high |
|---|---:|---:|---|---:|---|
| query and get | 13,400 | 4,996 | G1 -6,000/-8,000; W1's replies; A1's query and reply fields; D1's queryable | 8,000 / 1,600 | 1.60 / 0.32 |
| pubsub (declare, write, matching) | 10,000 | 4,050 | D1's subscriber; D2; W1's puts; R1; A1's sample fields | 7,200 / 3,100 | 1.79 / 0.76 |
| payload values (bytes, slice, string, writer, reader, serde, encoding, channels) | 10,650 | 10,552 | none | 10,650 | 1.01 |
| key expressions | 5,016 | 1,725 | K1 -2,000/-2,500 | 3,750 / 2,500 | 2.18 / 1.46 |
| ownership, closures, codes | 5,171 | 1,036 | X1 -1,500/-2,000; R1 | 4,200 / 3,200 | see below |
| session and info (`z_open`, `zp_*`, config doors) | 4,400 | 2,238 | S1, S2 (U1 R1, B12) -8,000/-10,000, mostly session and scouting lines; their doors share not read, taken as 1,400 to 2,400 | 3,000 / 2,000 | 1.34 / 0.89 |
| liveliness | 1,454 | 1,003 | D1's token and liveliness subscriber | 900 / under | 0.90 / under |
| connectivity and info lines in doors | 816 | 4,350 | none here (section 4) | 816 | 0.19 |
| advanced lines in doors | 2,430 | 0 (in advanced) | U4 | U4's | |
| other | 400 | 1,846 | | | |

The residual's low end applies 63 % of a step's range to doors lines (U2's owned bodies are 63 % doors
lines: 27,262 of 43,467 B whole), its high end 100 %. "Ownership" cannot be read against zenoh-pico by
name: its `z_*_drop`, `_take`, `_null` and `_check` bodies are classified into each type's family,
where wz's are one body per operation over `TypeFacts`; U2's own reading of the family (wz 8,586,
zenoh-pico 9,184, the doors area) is that it is under.

Findings against U2's design:

- **Payload values are at 1.0x, not 2.1x.** U2's table reads the family as 8,498 against "about 4,100".
  zenoh-pico's 4,100 is its `api.c` value doors alone; `serialization.c` (4,886 and its header) and
  `encoding.c` (1,386) are the same family and in zenoh-pico's doors job. Read whole, the family is
  10,650 against 10,552. Its storage, which zenoh-pico keeps in collections (about 11,300 B for bytes,
  strings, slices, arc slices and reference counts, 2,818 B for the channels' queues), is inside wz's
  figure (`Block` in `bytes.rs`), so by work the family is under 0.5x. The family needs no structural
  step; section 2.3 trims what is duplicated in it, which buys slack for the families U2 owns.
- **Key expressions stay at 1.5x to 2.2x after K1.** The bodies are `DeclaredKeyexpr::kept_with` 680,
  `z_declare_keyexpr` 532, `key_from` 523, `extended_from` 400, `store_canonized` 900 whole (315 lines,
  no step), `key_compose` 248, `KeyText::kept` 150: a door composes a key and keeps a copy of its text
  that the key arena already holds. K1's -2,000 to -2,500 removes the composition; parity needs the owned
  key expression to be the arena's handle and nothing else (no `KeyText` copy, `store_canonized` a write
  of the handle), about -3,300 in doors lines. That is K1's to take; this note asks it of K1 and does
  not write it.
- **Query and get, and pubsub, reach 1.0x only at U2's high end.** Their residuals at the low end are
  +3,000 and +3,150. G1 and D1, D2, W1 must land at their upper ranges with most of each range in doors
  lines; U6's door halves (4,758 doors lines in `keep_copy`, `QueryMarshal::reply`, `z_query_reply`) are
  the rest of the query family.
- **Liveliness and the session doors reach.**

### 2.3 Payload values: where the extra bytes are

| body (whole B) | what it does | zenoh-pico's counterpart (whole B) | the duplication |
|---|---|---|---|
| `z_bytes_writer_append` 723, `ByteBuf::reserve` 650, `write_into` 224 | the moved payload read (`read_moved_bytes`, inlined), its bytes and segment ends appended; a write into the current segment | `_z_bytes_writer_append_z_bytes` 84, `_z_bytes_writer_ensure_cache` 342, `_z_bytes_writer_write_all` 191, `_z_bytes_append_slice` 144 | `append_segments` and `write_all` are two bodies over the same reserve-then-copy, each inlined at its door; the segment-end table is written in each |
| `store_slice` 336, `StringState::boxed` 195, `store_owned_keyexpr` 182, `store_payload_over` 161, `store_bytes`, `store_string`, `store_owned_string` | write a made value (or its refusal) into the caller's owned block | the `_z_*_move` of each type, 30 to 200 B each | one body per value type, each the same: a refusal writes null and answers the room's code, a value writes its handle |
| `z_encoding_set_schema_from_substr` 244, `z_encoding_from_str` 98, `z_encoding_from_substr` 74, `store_encoding` 144, `HeldEncoding::write_at` 163 | split `id;schema`, look the prefix up in the transcribed table, keep the schema | `_z_encoding_convert_from_substr` 168, `z_encoding_set_schema_from_substr` 180 | three entries to one split-and-keep, each with its own copy of the schema write |
| `slice_from` 645 | every constructor of a payload, slice and string, one body by mode | about twenty `z_*_from_*` and `copy_from_*` doors, 90 to 165 B each | none: already the family form |
| `handlers::push` 583, `take_one` 318, `clear` 166, `install` 171 | the channels' queue under its lock | `_z_fifo_mt_*`, `_z_ring_mt_*` (collections) | the lock's lines (TD4 D5 calls them) |

serde (1,937 lines against `serialization.c`'s 5,343) and the channels (1,308 against 2,818 in
zenoh-pico's collections) are under and are left as they are.

### 2.4 Target

By the family classifier of 2.2 (doors lines of the payload family's bodies, each figure within about
300 B):

| body | today | target, low / high | step |
|---|---:|---:|---|
| the writer: one append body | about 1,600 | 1,000 / 1,300 | D-P1 |
| one store of a made value | about 900 | 400 / 550 | D-P2 |
| encoding's split-and-keep bodies | about 700 | 400 / 550 | D-P3 |
| the rest as it is: constructors through `slice_from`, views, iterator, reader, accessors, ownership rows, serde, the rest of encoding, the channels (TD4 D5 calls their lock) | about 7,450 | 7,450 / 7,450 | |
| **payload values** | **10,650** | **9,250 / 9,850** | |

The doors job's ceilings, summing to zenoh-pico's 31,798, that the main session reads each step
against (doors lines, the classifier of 2.2):

| family | ceiling | owner |
|---|---:|---|
| query and get | 5,000 | U2 G1, W1, A1, D1; U6 |
| pubsub | 4,100 | U2 D1, D2, W1, R1, A1 |
| payload values | 9,850 | this note: D-P1 to D-P3 |
| key expressions | 1,750 | U2 K1 (beyond its present range, 2.2) |
| ownership, closures, codes | 3,700 | U2 X1, R1; doors-g |
| session and info | 2,250 | U2 S1, S2; U1 R1 |
| liveliness | 1,000 | U2 D1; U6 |
| connectivity and info lines in doors | 800 | section 4 |
| advanced lines in doors | 2,400 | U4 |
| other | 948 | |
| **sum** | **31,798** | |

## 3. Text and interfaces (20,022 against 10,041)

### 3.1 zenoh-pico's flow

zenoh-pico writes and reads no address itself: a link's locator is `getaddrinfo`'s and
`inet_ntop`'s (`tcp_posix.c`, `link/transport/common/address.c` `_z_ip_port_to_endpoint` 316), a
multicast join reads `getifaddrs` and `if_nametoindex` (`__get_ip_from_iface` 310, in the multicast
job), the scout walks the interfaces once with an iterator (`_z_udp_unicast_interface_iterator_*` 388)
and the listen side lists its endpoints by one `getifaddrs` walk (`_z_socket_get_endpoints` 495). What
it owns is the locator and endpoint grammar (`endpoint.c` 3,154: parse a locator, its metadata and
config, write them back), the config's integer map (`protocol/config.c` 1,641, `net/config.c` 310),
string helpers (`utils/string.c` 1,511), the transport configs (`link/config/udp.c` 499, `tcp.c` 363),
ids (`uuid.c` 494) and the advanced subscriber's query text (763).

### 3.2 wz's bodies

| cluster | bodies (whole B, no step unless named) | zenoh-pico | where the extra bytes come from |
|---|---|---|---|
| address writer | `ipv6_text` 1,610, `address_text` 624, `put_ipv4` 367, `hexadecimal` 204, `decimal` 156, `write_locator` 305, the sinks' `write_str` 317 | `inet_ntop` (the C library) | wz writes RFC 5952 text itself, in a core that has no C library |
| address reader | `ipv6_groups` 454, `read_socket_addr_v6` 354, `ipv6_address` 273, `read_socket_addr` 254, `ipv4_address` 207, `Text::number` 141, `read_ipv6_addr` 98, `read_ip_addr` 93, `read_ipv4_addr` 52 | `getaddrinfo`, `inet_pton` | the same, for parsing |
| interfaces | `interface_indices_of_address` 974, `unicast_addresses_of_interface` 758, `FirstIpv4OfEach::next` 648, `unicast_addresses_of_multicast_interfaces` 509; in `open_group` 230 (A) | `_z_socket_get_endpoints` 495, `__get_ip_from_iface` 310, the scout's iterator 388 | four questions, each its own `getifaddrs` walk filling a `Vec`, over the same row rules |
| locator and endpoint grammar | `PicoEndpoint::read` 545, `read_dial_host` 515, `is_host_name` 168, `split_locator_and_config` 162, `checked_endpoint` 173, `config_value` 171; in `open_group` 904 (A), `open_links` 620 (U1-S1), `open_request` 342 (U2) | `endpoint.c` 3,154 | two readers of one grammar: the doors' `PicoEndpoint` and the runtime's `locator_text`, each splitting scheme, address and config |
| locator writer | `PicoEndpoint::write_text` 344 and 249 (two copies), `kept_text` 294, `ConnText::written` 275 (G), `engine_text` 64 | `_z_locator_to_string` 258, `_z_endpoint_to_string` 348 | the writer is generic over its sink and laid out once per sink |
| config | `zp_config_insert` 792, `ConfigEntries::get` 103, `zp_config_get` 94, `z_config_clone` 107, `z_config_default` 93 | `_zp_config_insert` 202, `_z_config_get` 66, the intmap's insert (collections) | the insert keeps the value text compacted in a fixed arena on every insert (a replaced key's text is moved out at once) and validates UTF-8 inline |
| ids | `zid_from_key_text` 424, `SessionZid::new` 176, `zid_is_bound` 144, `z_id_to_string` 125; `zid_hex` lines in U1-S1's and U4's bodies | `uuid.c` 494 | sixteen bytes read and written as hex in four bodies of three modules |
| string arrays | `StringArrayState::copied` 477, `string_array_push` 224, `free_string_array` 124, `z_string_array_*` about 300 | `z_string_array_*` (collections and doors) | at parity by work |
| advanced query text (U4) | `ask` 488 lines, `seconds_text`, `detect_publishers_on`, `detection_key`, `write_entity_adv_ke` | `_ze_advanced_subscriber_populate_query_params` 1,201 | U4's |

### 3.3 Target

Address text goes through the host where the host has a C library, as zenoh-pico's does. The core's
writer and reader stay for a build with none (an MCU's), behind the same two functions, so a locator's
text does not depend on which is linked: the tests read both forms over one corpus. On a POSIX host the
twin and the client already link the C library (the allocator, `getifaddrs`, the sockets), so the calls
add no dependency; on Windows the same two names are Winsock's (`inet_ntop`, `inet_pton` in Ws2_32),
the library the Windows host's sockets are made with. A locator's text then equals zenoh-pico's byte for byte
(`inet_ntop`'s compression of the longest zero run, its IPv4-mapped form), which is a parity behaviour
of its own.

The interfaces are one walk: `each_interface(visit)` over `getifaddrs`' list, the four questions each a
visit (a predicate and a fold into the caller's fixed buffer), no `Vec`. The `InterfaceTable` form the
tests drive stays the walk's input in tests.

The ids are one hex reader and one hex writer: the stated id's text, the credential-bound id's key text,
`z_id_to_string` and the advanced plane's zid keys each read or write sixteen bytes as hex today, in
four bodies of three modules.

By owner group (the job's owner lines today; a group's lines in other steps' bodies go with them):

| owner group | today | target, low / high | step |
|---|---:|---:|---|
| address text and its sinks (`text_out`, `address_text`), U4's lines apart | 5,343 | 1,100 / 1,600 | T1 |
| the advanced plane's query text (`text_out` lines in U4's bodies) | 1,728 | 800 / 1,000 | U4: a ceiling at zenoh-pico's 763 and its query parameters body |
| interfaces | 3,121 | 900 / 1,200 | T2 |
| locator and endpoint grammar, reader and writer (`locator_grammar`, `endpoint`, `locator_text`; A's 904 lines in the group's open among them) | 4,007 | 2,400 / 3,000 | T4, T5; A's open |
| config | 1,446 | 900 / 1,100 | T3 |
| ids (`credential_identity`, `session_zid`, `zid`, `zid_hex`) | 2,687 | 1,500 / 1,900 | T6; U1 S1 and U4 take their lines |
| string arrays | 1,207 | 1,000 / 1,207 | |
| **text and interfaces** | **20,022** (483 of it in per-function owners of these modules, in their rows' targets) | **8,600 / 11,007** | |

0.86x to 1.10x of 10,041. The high case's 966 over is the grammar's and the ids', where the open's
rewrites (U1 R1, U2 S1, A's group open) decide how many of today's readers are left.

## 4. Connectivity (8,677 against 5,584)

### 4.1 zenoh-pico's flow

A listener is a value in the session's list (closure, its transport filter, a sync group to wait on
undeclaration). When the read or lease task sees a peer come or go it builds one event value on its
stack and walks the listeners under the session lock, transport events before link events on arrival
and after them on departure (`_z_connectivity_peer_connected` 413, `_z_connectivity_peer_disconnected`
409, its three dispatches 1,187, whole). `z_info_transports` (398) and `z_info_links` (972) walk the
transport's peers
and call the closure with a value made from each (`_z_info_link_make` 281: the link's locator texts are
the link's own, made when it opened). Declaring a listener with history replays the peers first
(`z_declare_link_events_listener` 2,248, `z_declare_transport_events_listener` 1,935).

### 4.2 wz's bodies

| body (whole B; connectivity lines) | what it does | the extra |
|---|---|---|
| `Connectivity::fan` 938 (859), `next_listener`, `admit`, `take`, `take_any` (small) | walk the hub's own table of listener entries, each entry holding its listener's place by a count | a second table of the listeners beside their places (the hub's rows and the object slot's places), each call a hold and a let-go of the place |
| `Delivery::call` 287, `retire` | each listener's own lock (its gate), its calling thread and retired marks | a callback's life per listener, where every other entity has the row's (P11) |
| `undeclare_listener` 684 (363), `Connectivity::shutdown` 416, `declare_link_listener_row` 418, `declare_transport_listener_row` 292, `give_back_answering` 179, `value_clone` 252, `value_drop` 143, `tell_raw` 155 | the listener's place and the hub's entry, made and let go of in two steps | the second holder again |
| `z_info_transports` 961 (781), `z_info_links` 603 (430) | each walks the engine's rows and builds its value | two walks of one list, each with its own closure adoption and filter |
| `link_of_row` 412 (G), `{closure#1}::{closure#0}` 1,327 (G), `ConnText::written` 275 (G) | compose a link's source and destination text from the face row at each call | the text made at every event and every walk, where zenoh-pico's link holds it from its open |
| `Connectivity::declare` 7,374 whole, 1,336 lines (A) | the history walk, which reaches the group's members through the multicast dispatcher (4,248 of its bytes) | the group as a second session; A's |

### 4.3 Target

A listener is a row of the session's entity relation (kinds `TransportEvents` and `LinkEvents`), as
doors-g's P1d puts it on the entity handle and U2's R1 retires it: the hub's table and `Delivery` go, a
fan is a walk of the rows of a kind calling each row's callback under the row's latch (P11), and
undeclaration is the retire row. The two info doors are one walk over the face rows with a plane
argument. A link's two locator texts are written once, when its face is admitted, into the face row's
link column (U1 K3a), by T5's writer, and every value is views into them.

| body | target, low / high | step |
|---|---:|---|
| the event and info values from a face row (`event_of_row` and the link's views) | 300 / 500 | C3 |
| fan over the listener rows of a kind | 250 / 400 | C2 |
| info walk, one body, transports or links | 450 / 700 | C1 |
| listener declare: a D1 kind row, its history walk | 500 / 800 | C2 |
| history over face rows, group members among them (after A) | 300 / 500 | A |
| link and transport accessors | 450 / 650 | |
| the four closure families (one macro, as now) | 600 / 800 | |
| **connectivity** | **2,850 / 4,350** | |

0.51x to 0.78x of zenoh-pico's 5,584, after the 1,644 B of extension listener rows leave the job with
U4 and U1 P1 (1.2). The slack is the like-for-like reading's: zenoh-pico's link values are in its doors.

## 5. Scouting (8,983 against 2,361)

### 5.1 zenoh-pico's flow

`z_scout` (533, doors) reads `what`, the multicast locator and the timeout from the options or the
config, then `_z_scout_inner` (2,977 whole): opens one UDP link per interface that carries multicast
(the interface iterator), encodes one Scout into a 32-byte buffer and sends it on each link, waits
readable over the links until the timeout, decodes each datagram as a Hello and prepends it to a list
(`_z_scout_process_hello` 380), and returns the list, which `_z_scout` drains into the callback, newest
first as the list was built. A hello lent to the callback is the list's element; its clone is a copy.

### 5.2 wz's bodies

| body (whole B) | the extra |
|---|---|
| `z_scout` 2,885 | the door holds the window's run, the delivery and the hello's lend inline; `ScoutConfig::read` 1,018 and `config_number` 225 read the same keys the open reads, by a second reader |
| `window_hellos` 2,803, `hold_table` 544, `ScoutWindow::write_in` 190 | the window's sockets, sends and reads, plus a process-wide hello table claimed per scout (waited for when another thread holds it) |
| `HelloTable::stage` 1,220, `HelloRow::locator_views` 706, `z_hello_clone` 529, `KeptHello`, `HelloState` | a hello in three layouts: the table's row, the lent `HelloState` over a `StringArrayState`, and the kept clone; each conversion a body |
| `EngineHost::execute_transition_content` 474, `guard_holds` 73 (H1) | the scouting machine's interpreter glue; ADR 0168's compiled machine (H1) removes it |
| `open_request`'s scouting lines 635 (U2) | the open's scout for peers; U2 S1's |

### 5.3 Target

The window is one loop on the caller's thread over the ask sockets (one per interface, opened by T2's
walk), the scouting machine compiled (H1); a hello is one row layout (zid, role, locator count and
ends, the locators' text in one block), which the table holds, the callback is lent and a clone copies;
the table is claimed through one called lock; the door reads its keys through the open's reader.

| body | target, low / high | step |
|---|---:|---|
| the window, one loop | 1,200 / 1,600 | S3 |
| a Hello decoded into a row | 300 / 500 | S2 |
| delivery newest first, the lend | 200 / 300 | S2 |
| `z_scout`, keys through the open's reader | 300 / 500 | S1 |
| hello doors and the hello closure family | 350 / 550 | |
| **scouting** | **2,350 / 3,450** | |

1.00x to 1.46x of zenoh-pico's 2,361 by owner lines; 0.71x to 1.05x of its like-for-like 3,290 (its
`z_scout` and hello doors are in its doors job).

## 6. Tasks (26,630 against 10,534)

### 6.1 zenoh-pico's flow, and the thread question

zenoh-pico 1.10.2 runs every task as a future of one executor: `_z_executor_spin` pops a ready or due
task from a hashmap, a deque and a sleep queue and calls its function, which answers running, sleeping
until a time, suspended or done (`executor.c` 1,073, its header 2,537). The multi-thread build runs the
executor on one background thread under a mutex and condition variable (`background_executor.c`
3,160); the read task (`_zp_unicast_read_task_fn` 1,712 whole) reads a batch from each ready socket and
processes its messages, the lease and keep-alive tasks (`lease.c` 1,089) are timed futures, and
`zp_start_lease_task` is a no-op. The single-thread build keeps the executor and drops the background
thread, its lock and condition variable; the program calls `zp_spin_once`.

wz has no executor: the twin's read task is one thread running the pump, which reads every ready face
and does each face's lease, keep-alive and dial again at the face's due time (`left_due_ms`,
`service_due`), and `zp_start_lease_task` is the same no-op. So the 6,770 B of zenoh-pico's executor and
background executor have no wz counterpart, and the job's excess is not the thread.

**Can the one-thread form drop the task and lock layers for the twin?** No, by the twin's contract: its
case requires `THREADED` and refuses `SINGLE_THREADED` (`capability_cost_gate.py`, the case
`pico-api-coop-nostd`), because it is zenoh-pico's default build, whose multi-thread arm is what the
280,287 B measure (the owner's ruling of 2026-11-28 on the twin's bundle). A program on it may call any
door on any thread while the read task runs, which is the lock's reason. Dropping the layers would
compare wz's one-thread image with zenoh-pico's multi-thread one; that is a change of the twin's bundle,
the owner's to make, not a step. The one-thread form already exists and is the client
(`pico-client-coop-nostd`, `SINGLE_THREADED`), and it is the evidence: with no thread and the session's
lock a flag, the client still carries tasks 10,109 against zenoh-pico's 4,104 and system 5,178 against
3,008. The excess of both jobs is the supervisor, the L2 drive and the host glue, not the thread; the
lock lines the client keeps (`wz_host_sync` 1,423, `in_place` 375, `unix` 300, in the channels' queue,
the drive and the contended take) are what a one-thread form of the host's lock removes (Y3).

### 6.2 wz's bodies

| owner (tasks lines) | bodies | owning step |
|---|---|---|
| `wz_runtime_coop::faces` 13,875 | `link_wait` 1,486, `read_faces` 1,170, `drive_link` 1,140, `open_links` 769, `end_links` 695, `node_is_held` 545, `next_input` 538, `remove_face` 536, `face_turn` 513, `place_link_session` 507; small bodies 3,277 | U1 S1 and K3: the face supervisor (`LinkSupervisor`, `FaceSite`, `FaceAt`, `Wire`) is the second holder of a face U1 deletes |
| `wz_session_core::drive` 3,726 | the L2 receive: `read_control_in_place`, `dispatch_datagram`, `fragment_in_place`, `admit_head_in_place` | TR |
| `wz_runtime_coop::transport::state` 3,302 | `open_group` 1,064 (A), `link_wait` 511, `place_link_session` 355, `next_up_face` 302 (U1-S1), `get_on_wire` 290 (U6) | A, U1 S1, U6 |
| `wz_session_core::driver_loop` 2,671 | the sink's record and walk (`EventSink`), `take_record` 537 | HAND (RecordHand), WALK |
| `tx_lease` 872, `tx_deadline` 357 | the send's batch lease and its deadline | TR, H2 |
| `session_drive` 794, `transport_timers` 520, `lease` 197 | `step_pump` 318, `LinksLent::init_in` 227, the timers | U1 S1, H2 |

### 6.3 Target

| body | target, low / high | owner |
|---|---:|---|
| the pump's wait and read over the face rows (with the face rows' L0 column) | 1,800 / 3,000 | U1 S1, K3b |
| due work: lease, keep-alive, dial again, as the face rows' due times | 700 / 1,200 | U1 S1's look, H2 |
| the read task: start, stop, join, one wait | 400 / 800 | K1 |
| the L2 receive's tasks lines | 1,500 / 2,500 | TR |
| the send's lease and deadline | 600 / 1,000 | TR, H2 |
| the record walk | 500 / 900 | HAND, WALK |
| **tasks** | **5,500 / 9,400** | |

0.52x to 0.89x of 10,534, with no executor. The condition is that `LinkSupervisor` is deleted, not
rewritten: its 13,875 B are more than zenoh-pico's whole job. The ceilings each owner meets, in tasks
lines, are the table's high column; the main session reads them in the job gate (E0).

## 7. System and lock (22,575 against 4,403)

### 7.1 zenoh-pico's flow

`system/unix/system.c` (2,655) wraps the C library: `pthread_mutex_*`, `pthread_cond_*`,
`pthread_create`, the clocks, `z_random_*`, `z_sleep_*`; `platform.c` (313) the exported `z_mutex_*`,
`z_condvar_*`, `z_task_*` shells; `atomic.c` and its header (318) the atomics. Every take and release is
a call of `_z_mutex_lock` or a wrapper, whose bytes are the caller's. The heap is the C library's
`malloc`, uncounted, called at each site.

### 7.2 wz's bodies

| cluster | owner lines (B) | where it is |
|---|---:|---|
| the lock's in-line takes and releases | `wz_host_sync` 10,280, `in_place` 3,129, `plane_lock` 176, `core::sync::atomic` 107 | inlined into 89 and 75 bodies: the read's (`deliver`'s closure, `read_faces`, `drive_link`, `DirectSink`), the doors' (`close`, `z_open`, the drops of the C objects) and the doors' own locks |
| the host's waits | `wz_host_sync::unix` 915 and the small bodies | the futex wait and wake, `sleep_us`, `RawCondvar::wait_until`; zenoh-pico's are the C library's |
| the allocator's glue | `wz_capi_pico::os::no_std_host` 3,721 (2,157 in small bodies) | `CHeap`'s `alloc`, `dealloc`, `realloc`: the layout's test and the C call inlined at every allocation site of the image |
| platform doors and the clock | `os::unix` 887, `platform` 470, `sync` 321, `wz_runtime_posix` 397, `wz_runtime_coop::time` 389, `timer` 77 | at parity with `system.c` and `platform.c` |
| atomics and shared counts | `portable_atomic` 1,118, `alloc::sync` 446 | `Arc`'s drop of `RowOrder`, `LatchedRow`, `Sequenced`, `FdWake`; the faces' atomics (U1 K3b deletes them) |

### 7.3 What TD4 prices and what it leaves

TD4 (`door-entry.md`) makes the doors' holds and the doors' own locks called takes (D1 to D5) and walks
the callback table once (D6): -3,200 to -6,200 of `wz_host_sync` and `in_place` (13,409 today), with
the read's holds in line on purpose (about 3,700 B of the top bodies: the receive's instruction count,
3,020 against 2,759 a message with every take out of line). It leaves:

- **the read's in-line holds.** After U1 S1 the read is the pump's few sites (a face's read slot, the
  session per record handed), not today's 20 bodies; the bytes of today's sites go with the bodies S1
  deletes. What stays is a handful of sites. Y2 makes them calls once S1 has landed, read against the
  receive count: an out-of-line take adds about ten instructions to a message with two holds, under 1 %
  of 2,759, where TD4's 9 % was for every typed take of today's many.
- **the allocator's glue** (3,721), which TD4 does not touch: Y1.
- **the one-thread form's lock**, which TD4 leaves as it is (its section 3: "the client keeps its session
  lock as it is"): Y3, the client's.

### 7.4 Target

| body | target, low / high | step |
|---|---:|---|
| platform doors and the clock | 2,100 / 2,500 | (U1 S1 takes the time lines in the pump) |
| the lock's bodies: `RawLock` take, release, contended, wake; `RawCondvar`; the host's waits | 750 / 1,100 | |
| the doors' call sites after U2's families and TD4 | 500 / 1,100 | TD4, U2 |
| the read's holds after U1 S1 | 100 / 420 | Y2 |
| the allocator's glue, out of line | 300 / 600 | Y1 |
| atomics and shared counts left | 300 / 600 | U1 K3b, U6 |
| **system and lock** | **4,050 / 6,320** | |

0.92x to 1.44x of 4,403 by owner lines. The high case's excess (1,900) is the lock's call sites, which
zenoh-pico charges to its callers (about 200 sites); read like for like, at about 8 B a call, zenoh-pico's
figure is about 6,000 and the high case 1.05x. The host's lock is not moved onto `pthread` to take its
bodies off the count: a lock and a condition variable are one movable word of their owner's
(`wz-host-sync`'s module doc), which statics and no-heap places need, and a `pthread_mutex_t` is neither.

## 8. Steps

Each step is one commit, keeps every existing test, and adds the tests named. "Lines" are the job's
owner lines on the main session's explain report at the step's SHA; a step whose figure does not fall
by at least half its low estimate is read by line before the next.

| step | change | files | prerequisites | est. B (job) | tests |
|---|---|---|---|---:|---|
| E0 | the six jobs in the size ledger: the job classifier of the closure analysis as a table of the gate, each job's owner lines and zenoh-pico's printed with their ratio, and a ceiling per job that only moves down | `scripts/lib/size_ledger_gate.py` and its selftest fixture | none | 0 | the selftest: a fixture report whose owners fall in known jobs sums each job; a job over its ceiling fails; a ceiling moved up fails, moved down passes; an owner no rule matches is reported, not dropped |
| D-P1 | the payload writer's one append body: `ByteBuf::append(bytes, ends)` out of line, `write_all` the append of no end, `append_segments` the append of the other's ends; `reserve` called from it alone | `wz-capi-pico/src/bytes.rs`, `serde.rs` | none | doors -300 / -600 | `bytes::tests`: three appended payloads read back as three slices through the slice iterator; a write after an append grows the last slice; an append to a shared block copies the block first and leaves the other holder's bytes; an append refused for room leaves the writer as it was and answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY` |
| D-P2 | one store of a made value: `store_made(out, made, &ValueFacts)` for bytes, slice, string, owned string and owned key expression; a refusal writes the type's null and answers the room's code | `bytes.rs`, `keyexpr.rs`, `abi.rs` | U2 R1 (the facts form) | doors -350 / -500 | `abi::tests`: each value kind's row writes its handle on success and its null on refusal, with that kind's code; the existing constructor table test (`slice_from`'s) unchanged |
| D-P3 | encoding: one split-and-keep body for `z_encoding_from_str`, `_from_substr`, `z_encoding_set_schema_from_substr` and `_from_str`; `store_encoding` and `HeldEncoding::write_at` one write | `encoding.rs` | none | doors -150 / -300 | the pure-function oracle (`pico_pure_function_oracle.rs`) for every id and table string unchanged; a schema set on an encoding with one replaces it; an id with no table entry keeps its number |
| T1 | address text through the host: `push_ip`, `push_socket_addr` and the `read_*_addr` readers call `inet_ntop` and `inet_pton` where the host has a C library (feature `host-address-text` of `wz-session-core`, on in the POSIX and Windows host presets), the core's own writer and reader otherwise | `wz-session-core/src/text_out.rs`, `address_text.rs`, `Cargo.toml`; the presets | none | text -3,700 / -4,000 | a corpus test run against both forms (on a POSIX test host): every IPv4 address class, IPv6 with the longest zero run first and last, two equal runs, an IPv4-mapped address, a scope id, the widest port; malformed text refused by both; a build without the feature compiles and passes the corpus with its own writer |
| T2 | the interfaces one walk: `each_interface(visit)` over the host's list, the four questions visits into the caller's fixed buffer, no `Vec` | `wz-runtime-posix/src/interfaces.rs`, `multicast.rs` | none (U5-4 and U3 TL3 call it) | text -1,900 / -2,200 | the existing `InterfaceTable::from_rows` tests as the walk's input: a down interface, one without multicast and one with a multicast address are never answered; a buffer fuller than the rows keeps the first rows and says so; "could not be read" stays its own answer |
| T3 | config: insert appends the value's text and leaves a replaced key's text dead; no held value is moved, and an insert the text after the last value cannot take is refused; one get | `wz-capi-pico/src/config.rs` | none | text -300 / -500 | an insert of a key held replaces its value and `zp_config_get` answers the new one; a pointer from `zp_config_get` of one key stays where it was across inserts of others, a replacement, a new key and inserts refused for a full text among them; a replaced value's text stays taken and an insert past the rest is refused with `_Z_ERR_CONFIG_FAILED_INSERT`, the config kept |
| T4 | one reader of the locator and endpoint grammar in the session core (scheme, address, metadata, config): the doors' `PicoEndpoint::read`, the runtime's `read_dial_host` and `parse_locator`, and the scout's `parse_multicast_locator` read through it | `wz-session-core/src/locator_grammar.rs`, `wz-runtime-coop/src/locator_text.rs`, `wz-capi-pico/src/endpoint.rs`, `scouting_host.rs` | none | text -600 / -1,000 | the grammar's table test: every scheme, a host name, an IPv6 address in brackets, a missing port, a config with two keys and an empty value, each read the same by every former reader; the refusals each reader made it makes |
| T5 | one locator writer, `write_locator(&mut dyn TextOut, ..)`, non-generic: `PicoEndpoint::write_text`'s two copies, `kept_text`, `ConnText::written` and `engine_text` call it | `text_out.rs`, `endpoint.rs`, `connectivity.rs` | T1 | text -500 / -800 | a locator written into a `FixedText`, a `SliceText` and a `String` is one text; a sink too short refuses and keeps no partial address |
| T6 | the ids one hex reader and one hex writer in the session core (`zid_hex::read`, `zid_hex::write`, both out of line): the stated id's text, the credential-bound id's key text (`zid_from_key_text`), `z_id_to_string` and `write_zenoh_hex` call them | `wz-session-core/src/zid_hex.rs`, `credential_identity.rs`, `session_zid.rs`; `wz-capi-pico/src/zid.rs` | none | text -600 / -1,000 | the existing id tests (a stated id read as the open reads it, the little-endian hex of `z_id_to_string`, a key text naming a bound id); odd-length and non-hex text refused by every caller as each refused it |
| C1 | the info doors one walk: `info_walk(session, plane, filter, closure)` over the face link rows; `z_info_transports` and `z_info_links` shells | `wz-capi-pico/src/connectivity.rs` | none | connectivity -700 / -1,000 | `connectivity_events.rs` and the info tests unchanged; a link filter holding an empty transport answers `Z_EINVAL` and consumes the closure; a NULL session answers `Z_ERR_NULL` after the closure is consumed |
| C2 | listeners as entity rows: the two listener kinds rows of the session's entity relation, the fan a walk of a kind's rows calling each row's callback under its latch, undeclaration the retire row; `Connectivity`'s table, `Delivery` and `ListenerState` go | `connectivity.rs`, `object_slot.rs` | U2 R1, D1; doors-g P1d; U1 K1 (entity-machine E3's one store); U2 X1 (the row's callback) | connectivity -2,000 / -2,800 | the order test (transport PUT then link PUT on arrival, link DELETE then transport DELETE on departure, with both listeners); a listener undeclared from its own callback is called no more and its drop runs as that call returns; history then changes, none missed or told twice; a full relation refuses the declare with `_Z_ERR_SYSTEM_OUT_OF_MEMORY` and runs the closure's drop; a build without `connectivity` refuses both kinds |
| C3 | a link's texts in its face row: the locator texts written once at admission (T5's writer) into the face row's link column; `link_of_row` and the event's value are views | `wz-session-core/src/face.rs`, `connectivity.rs` | U1 K3a; T5 | connectivity -600 / -900 | a link's `z_link_src` and `z_link_dst` equal the texts the face was admitted with; a face that leaves takes its texts with it and a value kept by `z_*_clone` keeps its own copy |
| S1 | the scout reads its keys through the open's config reader; `ScoutConfig::read` and `config_number` go | `wz-capi-pico/src/scout.rs`, `session.rs` | none (on U2 S1's reader once it lands) | scouting -700 / -1,000 | the existing `a_scout_*` config tests (stated id read as the open does, trimmed values, a mask that fits a byte, refused policies) unchanged |
| S2 | a hello one row layout (zid, role, locator count and ends, the text in one block): the table's row, the lent hello and the kept clone; `HelloState`, `KeptHello` and `locator_views` go | `wz-session-core/src/scouting_host.rs`, `scout.rs` | T4 | scouting -1,200 / -1,700 | the existing lend and clone tests (a lent locator array outliving the call, a long hello handed whole, a clone outliving the scouted one); a hello whose locators fill the row's text exactly; one past it is refused, not cut |
| S3 | the window one loop: the ask sockets opened by T2's walk, one Scout sent on each, one wait readable, each datagram staged; the table claimed through one called lock | `wz-capi-coop/src/scout.rs`, `wz-runtime-posix/src/scouting.rs`, `scout.rs` | T2; H1 (the compiled scouting machine) | scouting -1,500 / -2,000 | the window's tests over a test socket pair: one Scout per interface, two Hellos delivered newest first, the window ends within its budget with none; `the_static_table_is_waited_for_and_refused_only_to_its_own_thread` unchanged |
| K1 | the read task one body: the thread runs the pump's loop; start, stop and join through one record; `HandBack::wait`, `wait_for_let_go` and `IdleWait::wait` one wait on the pump's wait set with its due time | `wz-capi-coop/src/engine.rs`, `wz-runtime-coop` | U1 S1 | tasks, system and links -800 / -1,500 | start twice is one task; stop from a callback answers `_Z_ERR_INVALID` and stops nothing; stop returns once no callback runs; a session with the task stopped reads nothing and a put still writes; with no thread given the start answers `_Z_ERR_SYSTEM_GENERIC` |
| Y1 | the allocator's methods out of line: `CHeap`'s and the process heap's `alloc`, `alloc_zeroed`, `dealloc`, `realloc` each one body, the layout's test inside it | `wz-capi-pico/src/os/no_std_host.rs` | none | system -2,900 / -3,300 (each site keeps a call: about +400 / +800 in the callers' jobs) | a block of an alignment past `malloc`'s is aligned and released by `free`; a `realloc` across that alignment keeps the bytes; a zeroed block reads zero |
| Y2 | the read's remaining holds called (the pump's read slot and the session per record) | `wz-host-sync/src/lib.rs`, the pump | U1 S1; TD4 D2 | system -200 / -600 | the receive count of `ir-receive.md` read before and after, kept only within 1 %; the lock's tests |
| Y3 | the one-thread form of the host's lock: `wz-capi-pico`'s `single-thread`, the single-threaded arm stated, named in the client case's features and refused (`compile_error!`) beside `multi-thread` and beside the tokio engine, turns on `wz-host-sync`'s `one-thread`: `RawLock` a flag of loads and stores, a take on its holder its contended path, which waits on itself as the session's one-thread lock does and fails a debug build; `RawCondvar`'s notification nothing, its timed wait the sleep of its deadline; `spawn_fn` refused | `wz-host-sync/src/lib.rs`, `Cargo.toml`; `wz-capi-pico/Cargo.toml`, `src/lib.rs`; the client case | none | client system -900 / -1,400; twin 0 | under the feature: a take then a release, a try refused while held; a second take on the holder fails a debug build; a timed wait sleeps out its deadline unnotified and holds the lock again; a spawn is refused and its body dropped; through `wz-capi-pico`'s `single-thread`, a spawn refused; the thread tests out of a build with the feature; a build without it is today's |

## 9. Summary

| job | wz B | zenoh-pico B | target B, low / high | steps of this note | prerequisite |
|---|---:|---:|---|---|---|
| doors | 53,525 | 31,798 | 31,798 (the ceilings of 2.4); payload values 9,250 / 9,850 | E0, D-P1, D-P2, D-P3 | U2 G1, D1, D2, W1, K1 at their high ends; U2 R1 for D-P2; TD4 D5 |
| text and interfaces | 20,022 | 10,041 | 8,600 / 11,007 | T1, T2, T3, T4, T5, T6 | none for T1 to T4 and T6; T1 before T5; U4's ceiling for its query text; U1 R1, U2 S1 and A's open for the grammar's rest |
| connectivity | 8,677 | 5,584 | 2,850 / 4,350 | C1, C2, C3 | U2 R1, D1, X1; doors-g P1d; U1 K1 (E3), K3a; T5; A for the history |
| scouting | 8,983 | 2,361 | 2,350 / 3,450 | S1, S2, S3 | T2, T4; H1 (ADR 0168 compiled machine) |
| tasks | 26,630 | 10,534 | 5,500 / 9,400 | K1, E0 | U1 S1, K3b (the supervisor deleted); TR; H2; HAND |
| system and lock | 22,575 | 4,403 | 4,050 / 6,320 | Y1, Y2, Y3 | TD4 D1 to D5; U1 S1, K3b; U2's families |
| **sum** | **140,412** | **64,721** | **55,148 / 66,325** (doors at its ceiling) | | |

The six jobs come to 0.85x to 1.02x of zenoh-pico's sum, a reduction of 74,000 to 85,000 B from today,
of which this note's own steps are -19,000 to -25,700 (D-P 800 to 1,400; T 7,600 to 9,500; C 3,300 to
4,700; S 3,400 to 4,700; K1 800 to 1,500; Y1 and Y2 3,100 to 3,900) and the rest the owning steps' at
the ceilings set here. Y3 is the client's: -900 to -1,400 of its system job.

## 10. What this note does not claim

- No figure was built or measured by this lane. The readings are the explain report of `def2719abe`; the
  targets are estimates from the bodies named, each to be read on the main session's report at its SHA.
- That the doors job reaches 1.0x: it does only if U2's G1, D1, D2, W1 land at the high end of their
  ranges with nearly all of each range in doors lines, and K1 goes past its present range (2.2). This
  note's payload steps give 900 to 1,600 B of slack toward it, not the job.
- That tasks reach 1.0x by this note's steps: they reach it only when U1 S1 and K3b delete the face
  supervisor; this note sets the ceiling and adds K1.
- That T1's host text is free of behaviour: it changes the text of an address wherever wz's writer and
  `inet_ntop` differ today, which the corpus test reads before the step lands; zenoh-pico's text is
  `inet_ntop`'s, so a difference found is a parity defect of today's writer.
- The libc counting rule: T1 and the allocator read zero for what the C library does, as the report
  counts zenoh-pico's calls of it; if the owner rules the C library's routines counted, both bars rise.

## 11. Bodies removed, by step

Each step names the bodies its commit deletes, or takes out of the build it is for, beside what
replaces them. Nothing here was built or measured; the main session's explain report at each SHA is
the reading.

| step | removed | replaced by |
|---|---|---|
| T1 | from a build with `host-address-text` (`wz-capi-pico`'s `os-host`, the twin and the client): the core's address writer (`ipv6_text`, deleted, its loop now `put_ipv6_groups`; `put_ipv4`; the address branch of `address_text`) and reader (`ipv6_address`, `ipv6_groups`, `ipv4_address`, `Text::eat`), all compiled there for the tests alone; in every build, the cursor bodies of `read_socket_addr_v4` and `read_socket_addr_v6` | `host::write_ip` (`inet_ntop`) and `host::read` (`inet_pton`), Winsock's by DLL name on Windows; the socket readers split the brackets, scope and port and read the address once through the linked form; a build without the feature keeps the core's writer (`own_ip_text`) and reader (`own_ipv4_addr`, `own_ipv6_addr`) |
| T2 | `FirstIpv4OfEach` and its `Iterator::next` (the re-walk of the earlier entries); the three walks that filled a `Vec` (`unicast_addresses_of_multicast_interfaces_in`, `unicast_addresses_of_interface_in`, `indices_of_address_in` over `impl Iterator`) and the free functions' `Vec` answers | `each_interface`, one walk of `getifaddrs`' list handing each entry to a visit; the four questions visits (`unicast_of_multicast_in`, `unicast_of_interface_in`, `indices_of_address_in`, `multicast_interfaces_in`) over a `Source` (the host's walk, or a table's rows in tests) that fold into the caller's buffer through `Fold`, answering `Kept { len, more }`; one per interface by its index, not its name; the multicast plan asks with a test (`keep`) and a buffer of one where it wants the first that suits it |
| T3 | `ConfigEntries::insert`'s write over a value's own place, the last place grown into the free text, and the `room` and `place_end` of a row; the private `row` lookup, `get` out of line beside it | an insert appends the value after the last one and leaves the one it replaces dead, no held value moved; `stored` the one lookup, out of line, read by `get` and `c_str` |
| Y1 | the in-line forms of `CHeap`'s and `ProcessHeap`'s `alloc`, `alloc_zeroed`, `dealloc` and `realloc` (the layout's test and the C library's or the heap's call copied into every allocation site) | the same four methods, each one body out of line with the layout's test inside it; the aligned paths (`aligned_alloc`, `take_aligned`, `moved`) stay as they were |
| Y3 | in a build with `single-thread` (the client): each take's and release's exchange in line at every site of the host's lock and the release's test for a waiter, the contended take's spin and sleep on the word and the release's wake, the condition variable's mark, its wake and its wait on the word, and a spawn's start of a thread | a load and a store at a take, a store at a release, a contended take that waits on its holder, a notification that does nothing, a timed wait that sleeps out its deadline, a spawn refused; `RwLock` is left in its form of many threads |
| T4 | `split_locator_and_config`; `split_locator_parts`' own two searches and its three matches of where they fall; the cooperative runtime's reading of a scheme by prefix (`strip_prefix` per link) and its two scans of the text for `?` and `#` (`read_dial_host`, `socket_addr`); the scout's `udp/` prefix | `read_endpoint`, one reader answering `EndpointParts` (locator, scheme, address, metadata, config, and whether a tail follows) over one cut of the tail, `split_tail`, which `split_locator_parts` calls too; `PicoEndpoint::read`, the runtime's `scheme_of`, `socket_addr` and `read_dial_host`, and `parse_multicast_locator` read through it |
| D-P1 | the two bodies of the payload writer, `append_segments` and `write_all`, each with its own reserve, copy and end-table write, inlined at its door | `ByteBuf::append(bytes, segments)`, one body out of line and the one caller of `reserve`: `write_all` the append of no segments, which grows the last end, and `append_segments` the append of the other payload's ends; both thin calls of it |
| D-P3 | `z_encoding_from_str`'s own null tests, read of its C string and keeping, beside `_from_substr`'s; `HeldEncoding::set_schema`, the set's second making of the encoding it writes | `z_encoding_from_str` the substring door over `c_str_len`, as `z_encoding_set_schema_from_str` already was; `z_encoding_from_substr` the one split and keep, out of line; the set builds the encoding once and hands it to `HeldEncoding::write_at` for a held one or `store_encoding` (whose `place` writes through the same `write_at`) for a constant or the null one |

T1's corpus (`address_text::corpus`) found one address the two forms write apart, outside the corpus
the step names: an IPv4-compatible address (`::c000:280`), which the GNU C library writes
`::192.0.2.128` and the core, as `Ipv6Addr`'s `Display` and so zenoh, `::c000:280`. The core's
writer is left as it is, since a build whose links name their ends as zenoh does is held to that
`Display`; the host form writes the library's text, as zenoh-pico does, and a test pins the
difference on the GNU C library. Every address of the named corpus is written the same by both.

T2 leaves one count approximate: a scouting window is handed one interface past the most it asks on
(`WALKED`), so it still says it left interfaces out, but it counts one where more were. An
`#iface=` address held by more than eight interfaces is refused as held by eight.

T3 keeps zenoh-pico's guarantee for a borrow: a pointer `zp_config_get` lent for one key stays where
it was across every insert of another key, as zenoh-pico's does, since its map frees and allocates
only the replaced key's value. Compacting the text when it is full was weighed and refused, because
it moves the values other keys lend. What that costs is the text a replaced value leaves dead: it is
not taken back while the config lives, so a key replaced again and again fills the text and its
next insert is refused with `_Z_ERR_CONFIG_FAILED_INSERT`, where zenoh-pico's heap would take it.
Before T3 a value no longer than the one it replaced was written over the old place; a program that
keeps one config and replaces a key in a loop is the case this gives up.

T4 leaves the pico doors' `scheme_of` reading the scheme before the text's first `/` wherever it
falls, where `read_endpoint` reads it from the locator alone: the two differ only for a text whose
locator names no scheme and whose tail holds a `/`, which the door refuses as an unknown scheme
today and would hand to the engine as no scheme. Kept, so no refusal moves.

Y3 makes the form of one thread an explicit selector and not the absence of `multi-thread`: a
build that names neither is the single-threaded arm over the host's locks as they were, which every
size case of that arm but the client's still is. A library of one thread still runs a program's
other threads if the program has them; what it promises is zenoh-pico's single-threaded contract,
one call into the library at a time. A test harness runs its tests on threads of its own, so a
library built with the feature is tested one test at a time or by a filter that runs one.
