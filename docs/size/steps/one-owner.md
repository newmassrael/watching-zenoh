# One owner of each entity: the three layers collapsed (replacement ONE)

Status: design, 2026-12-18, lane `one-owner-1218`. Kind: **structural replacement ONE, step 0 of
its steps (the design tip)**; the five axes of section 3.6 assign every byte of the over. Nothing here was built or measured by this lane; every byte is read
from the explain reports named in section 1, and every estimate is marked as one.

The owner's charge is that every structural step so far was a small win and the gap never closed.
This note names why (section 2), states the structure that removes layers rather than bodies
(section 4), proves it against zenoh-pico entity by entity (section 3), and lays out the
migration (section 6) with the register's rows `ONE-*`.

## 1. The reading

The size ledger's explain reports (schema 6) of wz at `e05fe3eebb` (tree `22dc81999b`) against zenoh-pico at
`6a881c21dad1` (1.10.2), pinned GCC 13.3.0, read 2026-12-18: pico-api-coop-nostd,
pico-client-coop-nostd and pico-peer-coop. A row of a report is a part of one body placed by the
source line that wrote it; the byte counts are the reports' `bytes` per symbol, summed. Numbers
are api / client / peer unless a column says otherwise.

| case | wz | zenoh-pico | over |
|---|---:|---:|---:|
| api | 484,186 | 267,790 | +216,396 |
| client | 193,545 | 150,228 | +43,317 |
| peer | 239,796 | 158,543 | +81,253 |

By the crate that wrote the bytes (api): `wz-session-core` 164,583, `wz-capi-coop`
110,539, `wz-capi-pico` and its port 86,500, `wz-runtime-coop`
33,234, `wz-ext-pubsub` 26,443, the codecs and the SCE runtime
27,558, the platform crates 20,540. The api report's origins: generated code 18,985,
the SCE runtime 14,484, hand-written 429,708, no source line 21,009. So the gap is hand-written
code, and most of it sits in the three layers this note collapses.

Two lanes sent proof tables of their own cells for this note on 2026-12-18 and are read with it:
the declaration by layer (lane `decl-ult-1218`, not committed: client 24,119 B in the three layers
against zenoh-pico's 5,888 in `src/api`, `src/net` and `src/session`) and the doors by layer
(`docs/size/steps/doors-by-layer.md` on the branch `doors-cell-1218` at `cfd918f25e`: one entity
kept as three records, `EntityHandle` in the door, `RowRecord` in the engine, the row of
`SessionTables` in the core, each with its own making and letting go).

### 1.1 What this builds on, and what is new

Each entity here already has a design of its own cell, and this note changes none of their
readings: the faces as rows of one transport (`docs/size/steps/peer-rows.md`, R1 to R8 landed),
the faces as one row each written once and ended once (`docs/size/steps/peers-one-row.md`, PR-1,
PR-2, WW-ROW), the peer step as zenoh-pico's bodies (`docs/size/steps/peer-as-pico.md`, PF-*),
the read of a unit (`docs/size/steps/ww-u-row.md`), the one transport chart
(`docs/size/steps/ww-e-chart.md`), the declaration table (`docs/size/steps/one-declaration-table.md`,
DT), the filtered declaration (`docs/size/steps/one-filtered-declaration.md`, FD and DS-6), the
get (`docs/size/steps/one-get-method.md`, GQ folded), and the session's layers
(`docs/size/win-design/sessions-one-layer.md`, `docs/size/steps/one-session-layer.md`). Each of
them takes one family of one cell; the core's face table of `peer-rows.md` is one table today, and
the engine (`DirectFace`) and the runtime (`LinkSupervisor`) still hold the same face beside it.
What is new here is the unit and the sweep: the holder of an entity's state, deleted in every layer
it leaves, entity after entity over all three cases, with every live row of that entity a step of
one replacement judged when the entity has one owner.

## 2. Why the replacements so far stayed small

- **Each worked inside one cell of one layer.** The register's live rows that reach the link
  entity alone are 40 (section 6), from `WP-1` (550 to 1,350 B) and `PR-2` (14 to 174) to
  `WW-E` (1,675 to 3,275) and `RD-1` (1,700 to 11,000). Each takes one job of one layer and
  leaves the record of the entity in the other two, so each step's new body still translates into
  the next layer's form and its gain is that job's share of the duplication.
- **Moving a body deletes nothing.** `docs/size/steps/one-session-layer.md` section 6 measured it:
  DT-1 moved the engine's half of the declaration into the core and nostd grew 480 B. The
  engine's half moved byte for byte. A step deletes bytes only where the same fact is held, or the
  same work done, twice.
- **So the unit of a step here is a holder of state, not a function.** A holder is a struct of one
  layer that keeps a fact of an entity that another layer keeps too (its number, its key, where its
  link stands, its callback, its options), with every body that writes it, reads it back, keeps it
  in step with the other copy or translates it to the other layer's form. A step of this
  replacement deletes a holder whole, in every layer it leaves, and the translation bodies with it.

## 3. The completion proof table

### 3.1 How a body is given an entity

These rules and those of 3.6 are code in `scripts/lib/entity_image_gate.py`, the one classifier of
a body, which the image gate holds every reading to. The code reads each byte by the source line
it is attributed to (the lines `scripts/size-explain.sh '.'` prints), reads the module and the
file where a body's name says nothing, never a crate's name, and gives the platform's code and the
C door's own (handles, ownership, callbacks) the entities `system` and `abi`; the tables of
this section were read by hand before it and differ from its figures.

A row of a report is given to the first entity of this list whose pattern finds its name (wz: the
name without generic arguments, with its source module; zenoh-pico: the function and its file),
after the codec area (the wire, its own rows) and the row-storage modules (`slot_map`,
`bounded`, `row_pool`, `key_arena`, `tx_buf`, `byte_cells`, `runtime_cell`, `core`,
`alloc`, `heapless`, `wz_heap`, `wz_own`; zenoh-pico's `collections`) are taken apart as
`containers`: advanced, admin, scout, connectivity, interest (and replay), declaration
(`declare`, `undeclare`, `register`, `unregister` and the rows' admission), token, query
(get, querier, reply, queryable answer), queryable, publisher (put, write, write filter, matching),
subscriber (sample, push, hand-out), keyexpr (key, resource, canon, resolve), value (bytes,
encoding, slices, strings, text, endpoints), group (multicast), link (link, face, transport,
handshake, lease, read, accept, dial, socket), session (open, close, arena, region, clock). The
layer of a wz row is the crate of the line that wrote it: door (`wz-capi-pico`, `wz-capi-port`),
engine (`wz-capi-coop`), core (`wz-session-core`), runtime (`wz-runtime-coop`), platform
(`wz-runtime-posix`, `wz-host-sync`, `wz-platform`, `wz-session-mcu`), other (codecs, SCE
runtime, `wz-ext-pubsub`, `wz-keyexpr-match`, libraries). The layer of a zenoh-pico row is its
directory. Names are matched by pattern, so an entity's figure can be off by a few hundred bytes
either way (both lanes of section 1 say the same of theirs); the totals are the reports'.

### 3.2 Every entity by layer, api

| entity | door | engine | core | runtime | platform | other wz | wz | pico api | pico net | pico session | pico transport | pico protocol, collections, other | pico | over |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| link | 2,628 | 28,132 | 24,957 | 26,558 | 8,344 | 0 | 90,619 | 3,037 | 746 | 1,514 | 21,482 | 2,951 | 29,730 | +60,889 |
| decl | 6,887 | 14,316 | 20,497 | 272 | 242 | 181 | 42,395 | 1,007 | 3,998 | 4,386 | 0 | 48 | 9,439 | +32,956 |
| publisher | 4,345 | 13,405 | 12,339 | 2,669 | 565 | 34 | 33,357 | 2,222 | 2,591 | 465 | 0 | 188 | 5,466 | +27,891 |
| group | 320 | 13,019 | 13,139 | 562 | 6,334 | 257 | 33,631 | 37 | 0 | 83 | 10,114 | 443 | 10,677 | +22,954 |
| query | 10,764 | 10,809 | 10,678 | 355 | 425 | 54 | 33,085 | 3,351 | 2,483 | 7,009 | 1,033 | 877 | 14,753 | +18,332 |
| session | 9,902 | 12,467 | 3,106 | 780 | 721 | 39 | 27,015 | 1,306 | 946 | 1,611 | 0 | 7,815 | 11,678 | +15,337 |
| codec | 0 | 0 | 20,797 | 0 | 0 | 26,980 | 47,777 | 0 | 0 | 0 | 6,044 | 26,698 | 32,742 | +15,035 |
| interest | 19 | 10,356 | 4,488 | 285 | 350 | 72 | 15,570 | 0 | 631 | 6,454 | 0 | 0 | 7,085 | +8,485 |
| value | 16,065 | 883 | 7,357 | 1,073 | 131 | 145 | 25,654 | 3,918 | 2,638 | 0 | 4,655 | 6,590 | 17,801 | +7,853 |
| advanced | 13,181 | 1,459 | 3,698 | 125 | 391 | 26,454 | 45,308 | 35,583 | 0 | 1,374 | 633 | 2,201 | 39,791 | +5,517 |
| subscriber | 3,173 | 909 | 5,210 | 429 | 570 | 0 | 10,291 | 803 | 1,492 | 2,325 | 0 | 197 | 4,817 | +5,474 |
| scout | 2,388 | 2,073 | 1,986 | 0 | 1,825 | 145 | 8,417 | 711 | 147 | 2,260 | 25 | 15 | 3,158 | +5,259 |
| other | 2,252 | 1,003 | 0 | 0 | 0 | 43 | 3,298 | 499 | 308 | 0 | 0 | 0 | 807 | +2,491 |
| keyexpr | 2,561 | 747 | 6,650 | 4 | 40 | 4,798 | 14,800 | 1,239 | 0 | 11,700 | 0 | 217 | 13,156 | +1,644 |
| connectivity | 4,913 | 84 | 3,415 | 8 | 394 | 0 | 8,814 | 5,926 | 0 | 850 | 595 | 972 | 8,343 | +471 |
| admin | 4,746 | 35 | 1,482 | 0 | 16 | 39 | 6,318 | 2,085 | 0 | 506 | 0 | 4,620 | 7,211 | -893 |
| language | 863 | 0 | 0 | 0 | 0 | 0 | 863 | 0 | 0 | 0 | 0 | 3,369 | 3,369 | -2,506 |
| token | 1,493 | 842 | 1,023 | 114 | 192 | 0 | 3,664 | 918 | 3,323 | 3,984 | 0 | 0 | 8,225 | -4,561 |
| containers | 0 | 0 | 23,761 | 0 | 0 | 9,549 | 33,310 | 0 | 0 | 0 | 0 | 39,542 | 39,542 | -6,232 |
| **sum** | 86,500 | 110,539 | 164,583 | 33,234 | 20,540 | 68,790 | **484,186** | 62,642 | 19,303 | 44,521 | 44,581 | 96,743 | **267,790** | **+216,396** |

### 3.3 Every entity, the three cases

| entity | api wz / pico / over | client wz / pico / over | peer wz / pico / over | the three cases over |
|---|---|---|---|---:|
| link | 90,619 / 29,730 / +60,889 | 44,796 / 19,935 / +24,861 | 67,380 / 23,219 / +44,161 | +129,911 |
| decl | 42,395 / 9,439 / +32,956 | 24,420 / 5,392 / +19,028 | 24,684 / 5,392 / +19,292 | +71,276 |
| publisher | 33,357 / 5,466 / +27,891 | 16,525 / 4,394 / +12,131 | 17,609 / 4,394 / +13,215 | +53,237 |
| group | 33,631 / 10,677 / +22,954 | 0 / 164 / -164 | 53 / 164 / -111 | +22,679 |
| query | 33,085 / 14,753 / +18,332 | 305 / 2,988 / -2,683 | 285 / 2,988 / -2,703 | +12,946 |
| session | 27,015 / 11,678 / +15,337 | 11,917 / 7,751 / +4,166 | 15,024 / 8,173 / +6,851 | +26,354 |
| codec | 47,777 / 32,742 / +15,035 | 32,200 / 31,574 / +626 | 34,606 / 31,684 / +2,922 | +18,583 |
| interest | 15,570 / 7,085 / +8,485 | 3,802 / 5,535 / -1,733 | 4,236 / 5,535 / -1,299 | +5,453 |
| value | 25,654 / 17,801 / +7,853 | 18,186 / 17,172 / +1,014 | 20,499 / 17,336 / +3,163 | +12,030 |
| advanced | 45,308 / 39,791 / +5,517 | 2,278 / 4,348 / -2,070 | 2,278 / 4,348 / -2,070 | +1,377 |
| subscriber | 10,291 / 4,817 / +5,474 | 6,316 / 4,436 / +1,880 | 7,732 / 4,436 / +3,296 | +10,650 |
| scout | 8,417 / 3,158 / +5,259 | 95 / 329 / -234 | 8,400 / 3,158 / +5,242 | +10,267 |
| other | 3,298 / 807 / +2,491 | 2,394 / 405 / +1,989 | 2,233 / 405 / +1,828 | +6,308 |
| keyexpr | 14,800 / 13,156 / +1,644 | 14,441 / 12,912 / +1,529 | 14,457 / 12,912 / +1,545 | +4,718 |
| connectivity | 8,814 / 8,343 / +471 | - | - | +471 |
| admin | 6,318 / 7,211 / -893 | 48 / 48 / 0 | 48 / 48 / 0 | -893 |
| language | 863 / 3,369 / -2,506 | 625 / 3,238 / -2,613 | 574 / 3,359 / -2,785 | -7,904 |
| token | 3,664 / 8,225 / -4,561 | 0 / 975 / -975 | 0 / 975 / -975 | -6,511 |
| containers | 33,310 / 39,542 / -6,232 | 15,197 / 28,632 / -13,435 | 19,698 / 30,017 / -10,319 | -29,986 |
| **image** | 484,186 / 267,790 / +216,396 | 193,545 / 150,228 / +43,317 | 239,796 / 158,543 / +81,253 | |

Over zenoh-pico in the three cases together, the entities rank link (+129,911), declaration
(+71,276), publisher (+53,237), session (+26,354), group (+22,679, api alone), codec (+18,583),
query (+12,946, api alone; the client and the peer build no get), value (+12,030), subscriber
(+10,650), scout (+10,267), interest (+5,453), keyexpr (+4,718). Token, admin, language and the
containers are under zenoh-pico in every case: where wz keeps an entity in one table of one layer
it is already at or under zenoh-pico's bytes (the token's key arena, the declaration relation's
slot tables), which is the bound by construction section 5 uses.

### 3.4 Each entity: the holders in each layer, the bodies, and zenoh-pico's

The bodies are the largest four of each layer with the bytes api / client / peer, the rest
counted; zenoh-pico's are its largest five with the line each starts at under `vendor/zenoh-pico/`
(`(macro)` for a body a header's macro writes). A body's entity is the one most of its rows have.

**Link (the transport peer).** zenoh-pico keeps one record a peer,
`_z_transport_peer_unicast_t` (`include/zenoh-pico/transport/transport.h:117`, its common part at
:50): the socket, the remote id and kind, the received flag the lease reads, the two rx sequence
numbers, the stream flow state and its buffer, the defragmentation buffers and the remote
resources. Its read task (`src/transport/unicast/read.c:379`), lease task
(`src/transport/unicast/lease.c`) and accept task (`src/transport/unicast/accept.c`) walk the
transport's list of those records. wz keeps one peer in four holders:

- engine: `DirectFace` (`crates/wz-capi-coop/src/engine/direct.rs:5616`): the face's row number,
  its read slot (`RowRead`), its send part (`RowSite`), the link's session and body
  (`RowRoom<RowSession>`, `RowRoom<L::Body>`), end flags, the due word, the read half and up to
  twenty more words behind build forms;
- runtime: `LinkSupervisor` (`crates/wz-runtime-coop/src/faces.rs:3698`): each face's link and
  where it stands, the dials, the ports, the face numbers and a generation; `TransportState`
  (`crates/wz-runtime-coop/src/transport/state.rs:315`); the stream's own receive state
  (`StreamFlow`, `crates/wz-runtime-coop/src/stream_link.rs:2189`);
- core: `FacePlace` and `FaceUp` (`crates/wz-session-core/src/face_table.rs:51`), the face's
  row `FaceRow` (`crates/wz-session-core/src/face_row.rs:34`: its number, its life
  `FaceLife(UnicastLink)`, its peer's tables), and the link's session `SessionLinkActions`
  (`crates/wz-session-core/src/session_actions.rs`) with its timers;
- the record trait between them, `FaceRecord` (`faces.rs:318`), with `PlacedWire` and
  `FaceWire`, is the translation: the runtime reads the face's number and life off the core's
  row and its link off the engine's record.

- door: `Moved::joined_for_send` 259 / 259 / 259; `InCallback::run_thin` 334 / 77 / 77; `zp_start_read_task` 410 / 0 / 0; `interval` 159 / 159 / 159; 47 more, 1,881 / 1,292 / 1,488
- engine: `Session::seat_wait` 3,789 / 976 / 1,999; `Session::place_link_session` 2,697 / 1,919 / 2,452; `Session::look` 1,787 / 1,433 / 2,419; `Session::accept_links` 2,419 / 0 / 2,038; 52 more, 23,450 / 6,506 / 14,249
- core: `SessionState::look` 5,275 / 1,581 / 2,282; `fragment_in_face` 911 / 1,607 / 1,607; `SessionLinkActions::dispatch_network_message_in` 1,329 / 1,050 / 1,068; `TransportTimers::read_due` 1,139 / 1,031 / 1,069; 96 more, 18,605 / 8,803 / 12,132
- runtime: `StreamFlow::receive` 4,181 / 3,571 / 4,528; `<IpLinks as SessionLinks>::begin_initiator_for` 2,345 / 1,638 / 2,376; `LinkPlace::link` 1,171 / 1,028 / 1,183; `begin` 863 / 863 / 863; 86 more, 15,040 / 7,452 / 12,434
- platform: `PosixTcpSocket::connect_within` 758 / 753 / 753; `each_interface` 310 / 672 / 310; `PosixUdpSocket::open` 447 / 356 / 356; `<PosixUdpSocket as DatagramSocket>::bind_on_interface` 0 / 659 / 0; 32 more, 3,628 / 1,881 / 2,713
- other: `drop_glue` 267 / 0 / 0; `drop_glue` 0 / 191 / 0; `drop_glue` 53 / 53 / 53; `<::copy_into::{closure#0} as FnOnce>::call_once::{shim:vtable#0}` 83 / 0 / 0
- zenoh-pico: `_zp_unicast_read_task_fn` `src/transport/unicast/read.c:379` 1,627 / 252 / 1,432; `_z_transport_tx_send_n_msg` `src/transport/common/tx.c:286` 1,328 / 0 / 0; `_z_transport_peer_unicast_add` `src/transport/peer.c:184` 931 / 322 / 322; `_z_client_reopen_task_fn` `src/net/session.c:554` 922 / 906 / 906; `_z_unicast_handshake_open` `src/transport/unicast/transport.c:95` 850 / 850 / 850; 329 more, 24,983 / 17,950 / 20,416

**Declaration (subscriber, queryable, token, publisher's filter, querier, matching listener).**
zenoh-pico keeps one record an entity in the session's list (`_z_subscription_t`,
`src/session/subscription.c:164`), handed to the program as `_z_subscriber_t`, an id and a weak
session. wz keeps it three times: the door's handle and block (`EntityHandle`,
`crates/wz-capi-pico/src/entity_handle.rs:23`; `PlainPublisher`,
`crates/wz-capi-pico/src/pubsub.rs:1791`; `DeclaredKeyexpr`), the engine's record of the row
(`RowRecord`, the registry's `Dispatch` and sinks, `EngineRows`), and the core's one table of
entities (`SessionTables`, `crates/wz-session-core/src/session_tables.rs:4184`). The core's table
is already one relation for every kind; the two layers above it each keep their own record of the
row and their own refusals and undo (lane `decl-ult-1218`: the door's prologue, the engine's
untell, undo and refusal at write, the core's give-back).

- door: `PlainPublisher::declare` 687 / 1,004 / 1,004; `ByteBuf::own_table` 762 / 856 / 856; `DeclaredKeyexpr::keeping` 489 / 489 / 489; `z_declare_keyexpr` 432 / 432 / 432; 25 more, 4,510 / 2,681 / 2,681
- engine: `Session::declare_row` 5,224 / 3,492 / 3,475; `admit_to` 2,652 / 0 / 0; `Session::declare_matching` 1,031 / 898 / 897; `DirectSink::declare` 1,831 / 0 / 0; 16 more, 6,958 / 2,182 / 2,480
- core: `SessionTables::declare` 5,584 / 4,831 / 4,831; `SessionTables::undeclare` 2,522 / 2,080 / 2,080; `SlotObserverOf::dispatch_declare_record` 2,787 / 0 / 0; `SessionTables::declare_keyexpr_on` 1,166 / 1,154 / 1,154; 37 more, 10,136 / 6,891 / 6,837
- runtime: `LinkShape::claim` 166 / 0 / 166; `ExecutorState::claim_none` 63 / 63 / 63
- zenoh-pico: `_z_register_resource_inner` `src/session/resource.c:130` 835 / 835 / 835; `_z_register_queryable` `src/net/primitives.c:320` 622 / 0 / 0; `_z_register_subscriber` `src/net/primitives.c:210` 618 / 618 / 618; `_z_register_subscription` `src/session/subscription.c:164` 605 / 570 / 570; `_z_declared_keyexpr_intmap_entry_elem_free` (macro) 534 / 0 / 0; 45 more, 6,586 / 3,666 / 3,666

**Publisher (the put).** zenoh-pico's publisher is its key, its QoS and its filter
(`_z_publisher_t`); `_z_write` (`src/net/primitives.c:170`, 295 B) builds the message and calls
the transport. wz holds the put's facts in the door (`SendParts`, `PublisherQos`, the
publisher's bits word), decides it in the engine (`decide_put`, the filter's row, the plan, the
legs, the pinned hand-out), and places it in the core (`send_place`, `TxRoute`).

- door: `batch_door` 2,299 / 1,648 / 1,618; `write_family` 1,364 / 1,329 / 1,329; `SendParts::of` 637 / 622 / 622; `SendParts::fold` 470 / 417 / 417; 25 more, 1,901 / 1,231 / 1,231
- engine: `Session::decide_put` 2,071 / 1,644 / 1,742; `Session::call_pinned` 3,423 / 176 / 176; `Session::put_on_faces` 3,516 / 0 / 0; `Session::put_on_dial::{closure#0}` 0 / 2,389 / 0; 23 more, 9,713 / 4,068 / 7,327
- core: `TxRoute::write` 514 / 3,285 / 3,435; `UnicastLink::input` 1,643 / 1,299 / 1,400; `PlaceState::push_within` 2,120 / 0 / 0; `PlaceState::chain_from` 1,987 / 0 / 0; 36 more, 2,652 / 632 / 717
- runtime: `LinkSupervisor::put_session_waits` 464 / 0 / 0; `LinkSupervisor::put_link` 78 / 61 / 78; `<LinkBody as SessionDatagramLink>::holds_input` 61 / 61 / 61
- other: `GroupTxCore::push_riding` 541 / 0 / 0; `<TxWire as PlaceWire>::offer` 306 / 0 / 0; `GroupTxCore::send_unframed` 112 / 0 / 0
- zenoh-pico: `_z_write_filter_create` `src/net/filtering.c:228` 1,142 / 1,001 / 1,001; `_z_publisher_put_impl` `src/api/api.c:1481` 953 / 446 / 446; `_z_publisher_delete_impl` `src/api/api.c:1588` 568 / 233 / 233; `_z_write_filter_callback` `src/net/filtering.c:194` 530 / 471 / 471; `_z_write_filter_session_unregister` `src/net/filtering.c:165` 295 / 271 / 271; 52 more, 2,574 / 2,201 / 2,201

**Group (the multicast transport peer).** zenoh-pico's is `_z_transport_multicast_t` with
`_z_transport_peer_multicast_t` (`transport.h:91`), read by
`_z_multicast_handle_transport_message` (`src/transport/multicast/rx.c`). wz's group is a face
row of its own kind with its members, stepped through the engine's `group` and `direct`
modules over the core's `multicast_dispatch` and `group_step`.

- door: `opened_group` 56 / 0 / 53; `_z_sync_group_notifier_drop` 12 / 0 / 0
- engine: `Session::settle_groups` 3,341 / 0 / 0; `Session::group_life` 3,194 / 0 / 0; `Session::step_group` 2,816 / 0 / 0; `tell_group` 1,483 / 0 / 0; 25 more, 6,514 / 0 / 0
- core: `StepReads::take` 4,937 / 0 / 0; `<SessionState as GroupFaces>::join_group` 2,620 / 0 / 0; `MulticastDispatcher::meet_join_seated` 1,083 / 0 / 0; `<StepReads as FaceRx>::take_held` 822 / 0 / 0; 16 more, 3,511 / 0 / 0
- runtime: `TransportState::open_group` 3,894 / 0 / 0
- platform: `HostGroupReceive::read_socket` 495 / 0 / 0; `<PosixUdpSocket as MulticastSocket>::set_multicast_interface` 184 / 0 / 0; `<PosixUdpSocket as MulticastSocket>::set_multicast_hops` 104 / 0 / 0; `<HostGroupTransport as GroupTransport>::close` 102 / 0 / 0; 2 more, 111 / 0 / 0
- other: `GroupTxCore::join_at_once` 888 / 0 / 0; `GroupTxCore::own_sends` 78 / 0 / 0; `<GroupLink as GroupTransport>::close` 43 / 0 / 0
- zenoh-pico: `_z_multicast_handle_transport_message` `src/transport/multicast/rx.c:468` 2,984 / 6 / 6; `_z_listen_udp_multicast` `src/link/transport/udp/udp_multicast_opencr.cpp:56` 1,386 / 0 / 0; `_zp_multicast_lease_task_fn` `src/transport/multicast/lease.c:136` 612 / 0 / 0; `_z_multicast_transport_create` `src/transport/multicast/transport.c:31` 540 / 6 / 6; `_z_open_udp_multicast` `src/link/transport/udp/udp_multicast_opencr.cpp:31` 538 / 0 / 0; 45 more, 4,769 / 138 / 138

**Query (get, querier, reply, queryable answer).** zenoh-pico: `_z_pending_query_t` in the
session's list, `_z_query` (`src/net/primitives.c:539`), `_z_trigger_queryables`
(`src/session/queryable.c:232`). wz: the door's order of a get (`order_get`, `GetMoved`) and
its copy of a query (`z_owned_query_t::keep_copy`), the engine's get (`get_on`,
`retire_gets_by`, `RequestLeg`), the core's pending gets, legs and held replies.

- door: `order_get` 3,456 / 0 / 0; `send_reply` 1,760 / 0 / 0; `z_owned_query_t::keep_copy` 1,442 / 0 / 0; `{closure#0}` 761 / 0 / 0; 66 more, 3,751 / 178 / 158
- engine: `Session::get_on` 6,940 / 0 / 0; `Session::hand_reply` 2,131 / 0 / 0; `Session::retire_gets_by` 1,546 / 0 / 0; `Session::reply_query` 1,451 / 0 / 0; 28 more, 5,951 / 90 / 90
- core: `SessionTables::take_get` 943 / 0 / 0; `SessionTables::settle_leg` 627 / 0 / 0; `ReplyKeyExpr::from_parameter_bytes_in` 491 / 0 / 0; `<MulticastReplySink as ResponseSink>::send_reply_parts` 489 / 0 / 0; 18 more, 3,007 / 37 / 37
- other: `<::end_answer::{closure#1}::{closure#0} as FnOnce>::call_once::{shim:vtable#0}` 76 / 0 / 0
- zenoh-pico: `_z_trigger_queryables` `src/session/queryable.c:232` 2,016 / 0 / 0; `_z_query` `src/net/primitives.c:539` 1,061 / 0 / 0; `_z_trigger_query_reply_partial_inner` `src/session/query.c:106` 704 / 0 / 0; `_z_handle_request` `src/session/rx.c:93` 636 / 573 / 573; `z_querier_get_with_parameters_substr` `src/api/api.c:1888` 615 / 0 / 0; 163 more, 10,994 / 2,585 / 2,585

**Session.** zenoh-pico's session is one struct, `_z_session_t`
(`include/zenoh-pico/net/session.h:121`), its owned handle an rc of it. wz's is the door's
`PicoSessionHandle` (`crates/wz-capi-pico/src/session.rs:853`: the drive and the pico-side
`PicoSessionExt`), the engine's `Session` (`crates/wz-capi-coop/src/engine.rs:3058`: its state
behind its lock and some forty fields beside it, most behind build forms) and the core's
`SessionState` (`crates/wz-session-core/src/session_state.rs:127`).

- door: `place_session` 5,718 / 2,041 / 3,913; `enumerate_peers` 556 / 348 / 348; `declaration_prologue` 545 / 353 / 442; `z_open` 552 / 276 / 270; 59 more, 3,384 / 2,189 / 2,189
- engine: `Session::assemble` 5,188 / 2,819 / 3,771; `Session::close` 1,508 / 608 / 618; `Session::next_peer` 395 / 370 / 373; `RuntimeTables::laid_runtime` 373 / 373 / 373; 31 more, 5,368 / 1,104 / 1,213
- core: `<LentRecords as EachRecord>::take_record_apart` 1,222 / 476 / 476; `WireZid::trimmed` 269 / 269 / 269; `lay_peer_pools` 430 / 0 / 430; `keepalive_deadlines` 198 / 177 / 177; 17 more, 2,073 / 715 / 721
- runtime: `place_head` 43 / 43 / 43; `<OwnerHeld as DrawsEntropy>::try_draw` 78 / 0 / 0; `Shared::last_placed` 36 / 36 / 36; `CoopTime::ms_at` 34 / 34 / 34; 3 more, 29 / 29 / 29
- platform: `wall_clock` 87 / 0 / 0; `<PosixClock as ClockSource>::now_us` 32 / 32 / 32
- other: `aligned_alloc` 82 / 40 / 40; `<RefCell as DrawsEntropy>::try_draw` 0 / 111 / 111; `<Owed as Drop>::drop` 43 / 34 / 34; `moved` 72 / 0 / 0; 8 more, 123 / 81 / 81
- zenoh-pico: `_z_executor_get_next_fut` `src/runtime/executor.c:63` 760 / 760 / 760; `_z_open` `src/net/session.c:510` 691 / 385 / 691; `_z_session_init` `src/session/utils.c:57` 683 / 764 / 764; `z_open` `src/api/api.c:919` 611 / 512 / 512; `_z_time_range_parse_duration` `src/utils/time_range.c:39` 574 / 574 / 574; 93 more, 7,829 / 4,639 / 4,639

**Interest (interests, replay, declaration finals).** zenoh-pico: `src/session/interest.c`, one
list of interests and one replay of the session's lists (`_z_interest_replay_declare`). wz: the
core's told sets and the engine's replay (`replay.rs`, `told.rs`), with the declaration read
again for the group (`tell_groups_declared`, the second reader lane `g0l1` names).

- engine: `tell_rows` 1,400 / 1,504 / 1,493; `send_change` 954 / 785 / 1,040; `GroupNotes::answer_owed` 1,465 / 0 / 0; `<StageReplies as MemberReplies>::offer` 1,033 / 0 / 0; 17 more, 2,737 / 1,026 / 1,129
- core: `<SessionState as Telling>::read_row` 4,788 / 0 / 0; `SessionLinkActions::send_interest` 789 / 567 / 567; `<SessionState as Replays>::tell_groups_declared` 1,171 / 0 / 0; `write_end` 964 / 0 / 0; 6 more, 1,481 / 472 / 529
- runtime: `told_owes` 89 / 81 / 81
- other: `<ControlMsg as SendTo>::send_to` 0 / 5 / 57
- zenoh-pico: `_z_interest_process_declares` `src/session/interest.c:365` 798 / 753 / 753; `_z_interest_send_decl_queryable.part.0` `src/session/interest.c:103` 722 / 0 / 0; `_z_interest_send_decl_subscriber.part.0` `src/session/interest.c:64` 707 / 0 / 0; `_z_interest_send_decl_resource.part.0` `src/session/interest.c:35` 685 / 0 / 0; `_z_add_interest` `src/net/primitives.c:636` 656 / 656 / 656; 25 more, 3,808 / 4,391 / 4,391

**Subscriber (the sample handed out).** zenoh-pico: `_z_trigger_subscriptions_impl`
(`src/session/subscription.c:266`) walks the list and calls each callback. wz: the core's
hand-out (`pubsub::in_place`), the engine's deliveries and pinned calls, the door's sample
marshal.

- door: `SampleParts::write_kept` 1,179 / 1,106 / 1,106; `push` 505 / 418 / 418; `string_array_push` 281 / 246 / 262; `HeldEncoding::write_at` 176 / 176 / 176; 29 more, 1,287 / 1,067 / 1,352
- engine: `Session::hand_lent_push_held` 2,610 / 1,520 / 1,574; `Deliveries::pay_owed` 163 / 0 / 0; `Deliveries::leave` 150 / 0 / 0; `defer` 146 / 0 / 0; 7 more, 320 / 5 / 5
- core: `read_control_in_place` 2,163 / 1,336 / 1,972; `SubscriberPlace::write_listener` 556 / 489 / 489; `decode_source_info_payload` 283 / 0 / 0; `<SessionState as AddedFaces>::push_face` 248 / 0 / 217; 5 more, 277 / 0 / 33
- other: `drop_in_place` 647 / 220 / 521; `drop_in_place` 95 / 95 / 95
- zenoh-pico: `_z_trigger_subscriptions_impl` `src/session/subscription.c:266` 1,356 / 1,346 / 1,346; `_z_sample_steal_data` `src/net/sample.c:19` 328 / 328 / 328; `_z_sample_copy` `src/net/sample.c:81` 306 / 306 / 306; `_z_sample_copy_data` `src/net/sample.c:34` 285 / 285 / 285; `z_subscriber_keyexpr` `src/api/api.c:2407` 285 / 251 / 251; 55 more, 2,447 / 2,160 / 2,160

**Keyexpr (resource).** zenoh-pico: one list of resources (`src/session/resource.c`). wz: the
door's `DeclaredKeyexpr` and key makers, the engine's acquire, the core's keyexpr rows and key
arena. Near parity in every case; its holders fold into the declaration's (section 6).

- door: `key_make` 603 / 956 / 956; `key_from` 593 / 591 / 591; `key_pair` 383 / 383 / 383; `judge_canon` 224 / 197 / 197; 34 more, 1,377 / 1,063 / 1,063
- engine: `Session::order_of` 585 / 585 / 585; `Session::acquire_keyexpr_on_links` 371 / 302 / 299; `Session::release_keyexpr` 251 / 218 / 212; `in_canon_form` 171 / 235 / 235
- core: `canon_pass` 747 / 747 / 747; `admit_key` 703 / 681 / 681; `SessionTables::give_back` 328 / 325 / 325; `Pass::end_chunk` 306 / 306 / 306; 26 more, 3,490 / 3,167 / 3,166
- other: `keyexpr_walk` 1,183 / 1,183 / 1,183; `keyexpr_relation_dp` 1,146 / 1,146 / 1,146; `relate` 960 / 960 / 960; `keyexpr_chunk_relate` 871 / 871 / 871; 6 more, 1,125 / 1,100 / 1,116
- zenoh-pico: `_z_chunk_backward_intersects` (macro) 934 / 934 / 934; `_z_keyexpr_canonize` `src/session/keyexpr.c:313` 918 / 918 / 918; `_z_chunk_forward_intersects` (macro) 701 / 701 / 701; `_z_chunk_backward_includes` (macro) 694 / 694 / 694; `__zp_singleify` `src/session/keyexpr.c:220` 560 / 560 / 560; 82 more, 9,815 / 9,553 / 9,553

**Value (bytes, encodings, strings, endpoints' text).** The door's `z_bytes` chain
(`ChainWriter`), slices, strings and the endpoint readers. zenoh-pico's `src/collections/bytes.c`,
`slice.h`, `string.c`.

- door: `ChainWriter::write_all` 1,815 / 1,815 / 1,815; `lend_runs` 1,549 / 0 / 0; `slice_from` 773 / 773 / 773; `ChainWriter::gather` 636 / 636 / 636; 162 more, 11,663 / 10,697 / 10,970
- engine: `OpenEndpoints::walk` 424 / 384 / 384; `DirectFace::dial_endpoint` 176 / 135 / 176; `OpenEndpoints::admit::{closure#0}` 142 / 128 / 128; `OpenEndpoints::write_into::{closure#0}` 90 / 87 / 87; 1 more, 67 / 0 / 0
- core: `parse_group_locator` 1,449 / 0 / 0; `read_endpoint` 662 / 662 / 662; `read_link_config` 561 / 561 / 561; `EndpointView::address_parts` 309 / 309 / 309; 19 more, 3,731 / 603 / 2,223
- runtime: `reading` 361 / 361 / 361; `endpoint_extent` 280 / 280 / 280; `read_dial_host` 254 / 254 / 254; `EndpointTexts::write` 246 / 246 / 246; 2 more, 280 / 36 / 280
- platform: `index_of_name_bytes` 76 / 76 / 76
- other: `<::copy_to::{closure#0} as FnOnce>::call_once::{shim:vtable#0}` 99 / 99 / 99; `<::joined::{closure#0} as FnOnce>::call_once::{shim:vtable#0}` 81 / 81 / 81; `<::piece::{closure#0} as FnOnce>::call_once::{shim:vtable#0}` 51 / 51 / 51; `<::walk::{closure#0} as FnOnce>::call_once::{shim:vtable#0}` 33 / 33 / 33
- zenoh-pico: `_z_open_connect_locator` `src/net/session.c:189` 1,385 / 1,353 / 1,353; `_z_str_intmap_from_strn` `src/protocol/config.c:95` 541 / 541 / 541; `realloc` (macro) 465 / 465 / 465; `_z_locator_from_string` `src/link/endpoint.c:184` 453 / 453 / 453; `malloc` (macro) 430 / 430 / 430; 271 more, 14,999 / 14,328 / 14,492

### 3.5 What each layer adds that zenoh-pico has no counterpart for

- **The door** keeps a second record of each entity (the handle block with its key loan, the
  publisher's bits and QoS, the session handle's pico-side state) and the parts of each call
  (`SendParts`, `GetMoved`, `QueryMarshal`): zenoh-pico's `src/api` hands the call's own
  arguments to `src/net`. The doors lane reads its second copies at 0 counterpart in zenoh-pico:
  `SendParts::of` and `fold`, `GetMoved::of`, `QueryMarshal::write_at`.
- **The engine** keeps a record of every row the core holds (registry, reach, the told view) and a
  face record beside the core's face row (`DirectFace`), and writes each operation's decision
  before the core writes its effect: the seam's orders (`one-session-layer.md` 4.3).
- **The runtime** keeps a third view of each face (`LinkSupervisor`) and a receive state of the
  stream apart from the peer (`StreamFlow`).
- **The core** keeps the life of a face's link (`UnicastLink`) and the life of the link's
  session (`session_fsm_unicast`) as two machines (`WW-E`'s finding), and transport code that
  zenoh-pico counts in its transport (`OL-6a`, a move).

What of that is an itemized wz-only feature, which stays: little in these three images. Probed
by name over the bodies and the modules inlined into them (api / client / peer): the router role
303 / 287 / 290, the sample verdict 224 / 197 / 197, owed answers 482 / 95 / 361; the leaders and
owners of a multi-task read, the threads' reader, the ingress rules, the transport counts and the
prepared puts 0. The api image inlines 4,728 B from modules named `handed` (into `Session::pump`,
`row_turn`, `get_on`) and 15,297 from modules named `plan` (into `declare_subscriber_state`,
`walk_machine`, `SessionState::look`, `tell_faces`); whether those are a feature's or the
structure's is read by the step that owns their caller, before it deletes one. So most of the over is
structure, not features. The features that do stay are named where each entity's step reads its
holders: each is a policy or a column of the owner's row behind its Kconfig switch, default off,
and costs 0 B in an image that leaves it off (the owner's rulings: core defaults are zenoh-pico's,
a wire difference is one policy, a fork feature is a Kconfig switch off by default). The SCE
seam stays: the face's life and the link session are generated charts, and `WW-E` makes them one
chart; this replacement changes who holds the chart's state, not that it is generated.

### 3.6 The five axes: every byte of the over, body by body

One owner of each entity's state is needed and is not enough: the over is also the drive, the door,
the wire and the refusals. Every row of the three reports (wz and zenoh-pico alike) is given one of
five axes, or "not assigned", by these rules, first match:

1. the areas `language`, `heap`, `keyexpr` and the bytes no owner placed: not assigned;
2. the `codec` area: axis 4;
3. the `doors` area: axis 1 where the body keeps an entity's record (an entity handle, a
   declaration, the session's place and pico-side state, the open and the close), axis 3 otherwise;
4. a body that builds a second form of a value (`SendParts`, `SampleParts`, `GetMoved`,
   `QueryMarshal`, `SampleMarshal`, `ChainWriter`, a keep-copy, the bytes chain): axis 3;
5. a body of the read's turn, its waits or its deadlines (`row_turn`, `look`, `walk`, `pump`,
   `seat_wait`, `session_turn`, `TransportTimers`, a task, the keep-alive): axis 2;
6. a body that admits, refuses or undoes (`admit`, `refus`, `undo`, `untell`, `give_back`)
   in a family of entities: axis 5;
7. by the register's family (`deploy/size_register.toml`, the same patterns the size view
   uses, so the cells are the register's): `read-turn`, `tasks`, `lease` axis 2;
   `publish-tx`, `inbound`, `payload` axis 4; the entity families (`declare`, `matching`,
   `multicast`, `peers`, `open-close`, `transport`, `links`, `query`, `interest-replay`,
   `liveliness`, `connectivity`, `scouting`, `advanced`, `admin`, `sieve`) axis 1; any other
   family not assigned.

A body whose rows lie in two areas can give each area's rows its own axis. zenoh-pico has no
body of axis 5 of its own: its checks are lines inside the owner's body (`_z_register_*`,
`_z_declare_*`), so its bytes of that work count in axis 1 and axis 5's target is 0 beside them.
The rules read names, so a body can sit one axis off; the sums are the reports' to the byte.

| axis (wz / zenoh-pico / over) | api | client | peer |
|---|---|---|---|
| 1. one owner of each entity's state | 196,437 / 86,749 / +109,688 | 57,702 / 32,892 / +24,810 | 79,273 / 36,470 / +42,803 |
| 2. one drive: a read loop per transport | 43,705 / 13,917 / +29,788 | 17,652 / 5,987 / +11,665 | 26,483 / 8,475 / +18,008 |
| 3. the door a type mapping | 83,295 / 45,226 / +38,069 | 28,167 / 11,976 / +16,191 | 30,717 / 12,496 / +18,221 |
| 4. the wire in place, one dispatch | 90,330 / 41,410 / +48,920 | 52,072 / 39,718 / +12,354 | 56,124 / 39,828 / +16,296 |
| 5. one judgment, then an infallible record | 6,517 / 0 / +6,517 | 2,528 / 0 / +2,528 | 3,297 / 0 / +3,297 |
| not assigned: heap | 6,594 / 1,521 / +5,073 | 3,098 / 1,521 / +1,577 | 3,259 / 1,521 / +1,738 |
| not assigned: rest | 4,411 / 0 / +4,411 | 819 / 0 / +819 | 2,974 / 0 / +2,974 |
| not assigned: text | 6,828 / 3,245 / +3,583 | 3,201 / 3,245 / -44 | 4,444 / 3,245 / +1,199 |
| not assigned: platform | 3,924 / 2,095 / +1,829 | 3,423 / 1,231 / +2,192 | 3,700 / 1,231 / +2,469 |
| not assigned: residue | 1,424 / 0 / +1,424 | 878 / 0 / +878 | 1,070 / 0 / +1,070 |
| not assigned: (unclassified) | 782 / 0 / +782 | 311 / 0 / +311 | 311 / 0 / +311 |
| not assigned: interfaces | 963 / 617 / +346 | 939 / 342 / +597 | 963 / 342 / +621 |
| not assigned: keyexpr | 9,753 / 13,201 / -3,448 | 8,877 / 12,387 / -3,510 | 8,924 / 12,387 / -3,463 |
| not assigned: language | 29,223 / 59,809 / -30,586 | 13,878 / 40,929 / -27,051 | 18,257 / 42,548 / -24,291 |
| **sum** | over +216,396 | over +43,317 | over +81,253 |

The five axes hold 232,982 / 67,548 / 98,625 of the over; what is not assigned is -16,586 / -24,231 / -17,372,
and the two sum to the image's over, +216,396 / +43,317 / +81,253. The not-assigned rows are
the structure this note does not yet name: the heap (+5,073 api: the arena's own bodies), the
residue and the rest families (+5,835), the endpoints' text (+3,583), the platform (+1,829) and
the interfaces (+346); the language and the key expressions are under zenoh-pico (-30,586 and
-3,448 api: wz's core library against zenoh-pico's libc and string code, and the key matcher).

The largest bodies of each axis (api, B; a body's rows in other areas or axes are not in its figure):

- axis 1, wz: `Session::get_on` 5,918, `place_session` 5,528, `Session::declare_row` 5,043, `SessionTables::declare` 4,963, `Session::assemble` 4,765, `<SessionState as Telling>::read_row` 4,672; zenoh-pico: `ze_declare_advanced_subscriber` 3,158, `_z_multicast_handle_transport_message` 2,911, `ze_declare_advanced_publisher` 2,591, `_z_scout_inner` 1,930.
- axis 2, wz: `SessionState::look` 5,140, `StreamFlow::receive` 4,004, `Session::seat_wait` 3,736, `<IpLinks as SessionLinks>::begin_initiator_for` 2,335, `Session::session_turn` 2,147, `Session::pump` 2,028; zenoh-pico: `_zp_unicast_read_task_fn` 1,502, `_z_client_reopen_task_fn` 892, `_zp_unicast_accept_task_fn` 757, `_zp_unicast_lease_task_fn` 673.
- axis 3, wz: `order_get` 3,046, `walk_machine` 2,152, `ChainWriter::write_all` 1,815, `send_on_advanced` 1,726, `lend_runs` 1,549, `z_owned_query_t::keep_copy` 1,389; zenoh-pico: `__unsafe_ze_advanced_subscriber_handle_sample` 2,537, `_ze_admin_space_query_handler_impl` 1,668, `_ze_advanced_subscriber_liveliness_callback.part.0` 1,038, `_ze_admin_space_encode_link` 954.
- axis 4, wz: `lend_view` 7,060, `Session::put_on_faces` 3,368, `Session::call_pinned` 3,035, `Session::hand_lent_push_held` 2,451, `read_control` 2,428, `SlotObserverOf::dispatch_declare_record` 2,378; zenoh-pico: `_z_transport_tx_send_n_msg` 1,328, `_z_n_msg_copy` 1,296, `_z_trigger_subscriptions_impl` 1,110, `_z_handle_network_message` 707.
- axis 5, wz: `admit_to` 2,295, `SessionTables::admit_listener` 964, `<SessionState as LinkPlan>::port_refused` 763, `admit_key` 604, `<SessionState as Declarations>::undo` 421, `SessionTables::give_back` 288; zenoh-pico: none of its own.

The declaration is assigned by line, not by body. The coordinating session's line run of the
fifteen declaration bodies (client and api, `--lines`; client 16,718 B, api 21,530 B, the same
as the bodies' symbol bytes), sorted by the lane `decl-ult-1218` into what each line does:

| what the lines do | client | api | axis |
|---|---:|---:|---|
| refuse: guards, `Err` arms, give-backs, the undo after a link refused | 1,671 | 2,055 | 5 |
| admit: room, slot and quota checks of the row | 1,328 | 1,644 | 5 |
| carry: `Made`, `Stepped`, `Declared`, `KeyAdmitted`, `DeclareOrder` moved by value from layer to layer | 3,945 | 4,732 | 1 |
| key: canonising, cutting, numbering and holding the key | 3,901 | 4,211 | 1 |
| commit: lookups, the row and its word written | 2,353 | 3,570 | 1 |
| undecl and retract: three undeclaration bodies and the retraction facts made at the declaration | 3,015 | 4,547 | 1 |
| glue, tell, kind tails | 505 | 771 | 1 |

The table above takes each body's shares for its bytes in axes 1 and 5 (the bytes it has in the
key expressions' or the language's area stay not assigned), the peer at the client's shares:
1,018 / 583 of `declare_row` and 804 / 834 of `SessionTables::declare` go to axis 5, and
`admit_key` and `undo`, which the body rule gave axis 5 whole, keep there only their refusal
lines. Net, 899 / 723 / 611 B move from axis 1 to axis 5. Carry, the largest bucket, is axis 1's:
it is the price of three holders passing one declaration's state, and one owner deletes it. What
zenoh-pico spends on the same jobs, client: the key `_z_declare_resource`
(`src/net/primitives.c:96`) and `_z_register_resource_inner` (`src/session/resource.c:130`),
1,756 at most; the declaration and its row 2,170 at most, judging nothing apart
(`_z_register_subscription`, `src/session/subscription.c:164`, appends to its list); the
undeclaration `_z_undeclare_subscriber` (`src/net/primitives.c:265`) and
`_z_unregister_subscription` (`src/session/subscription.c:310`), 1,064.

## 4. The structure: one owner of each entity

The textbook rule (information expert; a single source of truth for each fact): each entity's
state has exactly one holder, a row of one table in one crate; every other layer holds a handle,
a row number and a generation, and no copy of any field; every operation on the entity is one
function of the owner, which builds its message, writes its row and calls its transport.

| entity | the owner (one row of one table) | where | what every other layer keeps | zenoh-pico's |
|---|---|---|---|---|
| link | `Peer`: the link (socket and flow), the remote id and kind, the sequence numbers, the lease facts, the life (the one chart), the defragmentation slot, the peer's tables | the session core's transport table, sized at the open | the engine: the read's scheduling and the platform's wait, no face record; the runtime: the socket's calls, no view of the faces; the door: a peer's number for the connectivity doors | `_z_transport_peer_unicast_t` |
| group | `Peer` of kind group, its members a column | same table | same | `_z_transport_peer_multicast_t` |
| declaration | the entity's row of the one relation (kind, key handle, id, callback, the kind's state) | `SessionTables` | the door: the row's handle and generation in the owned block; the engine: nothing | `_z_subscription_t` and its kin |
| publisher | the filter's row of the relation, its QoS in it | `SessionTables` | the door: the row's handle | `_z_publisher_t` |
| query | the pending get's row, its legs a column, its held replies rows of the same table | `SessionTables` | the door: the row's handle; the call's arguments passed through | `_z_pending_query_t` |
| session | `SessionState`, every field the engine's `Session` keeps beside it moved in or deleted | the session core | the door: the session's place; the engine: the read task and the waits | `_z_session_t` |
| interest | the interest's row and the told column of the relation | `SessionTables` | nothing | `_z_session_interest_t` |
| subscriber's hand-out | none of its own: one walk of the relation's rows of the kind | `SessionTables` | nothing | `_z_trigger_subscriptions_impl` |
| keyexpr | the key's row and its bytes in the key arena | `SessionTables` | the door: the row's handle | `_z_resource_t` |

- **The C ABI door is a type mapping.** A door converts the C arguments to the owner's types and
  calls one owner function; an owned block is the row's handle (heap.md 5.6: "the place a
  program's handle points at is the slab row"). It keeps no record and no part of a call.
- **The wire is read and written in place**, by the codec's views and layouts alone (the codec
  rows, `AX-*` and `C9-fin-*`); no layer keeps a second form of a message's facts.
- **The engine keeps what only the runtime can**: the read task or the program's drive, the waits
  on the platform's readiness, the timers' wake. It holds no session work, as
  `docs/size/win-design/sessions-one-layer.md` S0 states; this note adds that it holds no record.

## 5. The target

### 5.1 Bytes, per entity and case

The target of each entity is zenoh-pico's bytes of the same work in that case (1.0), plus the
itemized wz-only features the image turns on, read line by line (section 3.5; on link, the
subscriber and the query). Where wz is already
under zenoh-pico it keeps its bytes. The bound by construction: the jobs wz already writes as one
body over one table sit at 0.38 to 1.06 of zenoh-pico (`sessions-one-layer.md` section 1), and
the token, the containers and the language rows here are under it.

| entity | api now / target | client now / target | peer now / target |
|---|---|---|---|
| link | 90,619 / 30,033 | 44,796 / 20,222 | 67,380 / 23,509 |
| decl | 42,395 / 9,439 | 24,420 / 5,392 | 24,684 / 5,392 |
| publisher | 33,357 / 5,466 | 16,525 / 4,394 | 17,609 / 4,394 |
| group | 33,631 / 10,677 | 0 / 0 | 53 / 53 |
| query | 33,085 / 15,235 | 305 / 305 | 285 / 285 |
| session | 27,015 / 11,678 | 11,917 / 7,751 | 15,024 / 8,173 |
| interest | 15,570 / 7,085 | 3,802 / 3,802 | 4,236 / 4,236 |
| subscriber | 10,291 / 5,041 | 6,316 / 4,633 | 7,732 / 4,633 |
| keyexpr | 14,800 / 13,156 | 14,441 / 12,912 | 14,457 / 12,912 |
| value | 25,654 / 17,801 | 18,186 / 17,172 | 20,499 / 17,336 |
| scout | 8,417 / 3,158 | 95 / 95 | 8,400 / 3,158 |

The ONE rows' own parts (section 5.2) are what the folded rows leave of each gap; each row's new
body is estimated as zenoh-pico's share of the same job until its spike measures it (the owner's
ruling of 2026-12-18: a step starts after its spike shows new minus deleted at most 0 on every
image).

### 5.2 What covers the gap, entity by entity

The gap is the entity's bytes now less its target (5.1: zenoh-pico's bytes, plus the wz-only
features the image turns on, read line by line in 3.5: the router hook 303 / 287 / 290 on link,
the sample verdict 224 / 197 / 197 on the subscriber, the owed answers 482 / 95 / 361 on the
query). The folded rows are every live row of the entity (6.1), each counted at its own estimate
in each case it names, low to high. What their low estimates leave is the ONE row's own part, and
the row names the structure that deletes it. Bytes are api / client / peer.

| entity | gap | folded rows (low to high) | the ONE row's own part | the structure that deletes it |
|---|---|---|---|---|
| link | 60,586 / 24,574 / 43,871 | 40 rows: 28,196..54,225 / 20,792..42,857 / 16,172..39,646 | `ONE-link` 32,390 / 3,782 / 27,699 | the rest of the four holders' bodies: `wz-session-core`'s face and link-session bodies, `wz-runtime-coop`'s faces, stream and dial bodies, the engine's direct-face and seat bodies (by crate, unclaimed: core 19,793 / 13,395 / 15,482, runtime 15,661 / 8,790 / 14,365, engine 18,597 / 3,650 / 10,046); each is the owner's one body at zenoh-pico's bytes or goes |
| decl (and keyexpr) | 32,956 / 19,028 / 19,292 | 10 rows: 2,395..5,700 / 2,395..5,700 / 2,395..5,700 | `ONE-decl` 32,205 / 18,162 / 18,442 | the door's and the engine's records of the row and the core's admission and undo beside the one relation (unclaimed: core 16,189 / 10,375 / 10,117, engine 14,087 / 7,153 / 7,347, door 5,925 / 3,508 / 3,508), and the key's three holders (keyexpr's gap 1,644 / 1,529 / 1,545) |
| publisher | 27,891 / 12,131 / 13,215 | 13 rows: 16,222..21,830 / 7,616..13,088 / 9,116..15,988 | `ONE-put` 11,669 / 4,515 / 4,099 | the door's call parts and the engine's decision of the put (unclaimed: core 3,756 / 2,814 / 2,236, door 3,080 / 2,380 / 2,384, engine 5,486 / 3,422 / 3,094) |
| session | 15,337 / 4,166 / 6,851 | 8 rows: 4,480..14,225 / 530..4,975 / 4,480..14,225 | `ONE-session` 10,857 / 3,636 / 2,371 | the engine's `Session` fields beside the core's state and the door's place of the session (unclaimed: engine 12,314 / 4,579 / 5,588, door 7,117 / 3,109 / 4,835) |
| group (and scout) | 22,954 / 0 / 0 | 13 rows: 25,500..34,345 / 6,300..7,842 / 6,300..7,842 | `ONE-group` 3,432 / 0 / 4,292 | covered by the folded rows; the row's own part is the scout's residual (the scout a read of the group's peer row: unclaimed door 943 / 0 / 938, core 1,040 / 0 / 1,036) |
| query | 17,850 / 0 / 0 | 14 rows: 9,850..18,350 / 0..0 / 0..0 | `ONE-query` 8,000 / 0 / 0 | the door's order of a get and its copies of a query and the engine's get (unclaimed: engine 10,493, door 8,024, core 9,664) |
| subscriber | 5,250 / 1,683 / 3,099 | 0 rows: 0..0 / 0..0 / 0..0 | `ONE-sub` withdrawn | none: the hand-out is one walk already, and the gap is other entities' bodies and the features the image builds (6.2) |
| interest | 8,485 / 0 / 0 | 1 rows: 0..0 / 0..0 / 0..0 | `ONE-interest` 8,485 / 0 / 0 | the engine's replay and told view beside the core's told column (unclaimed: engine 8,078, core 4,488) |

Three entities are not ONE rows; their rows stay with their lanes, and what those leave is named
for them: the codec (gap 15,035 / 626 / 2,922, 8 rows 5,600..16,630 / 4,600..9,500 / 1,200..4,700, left 9,435 / 0 / 1,722: the wire read and written in place, no second form of a message's facts), the value types of
the door (gap 7,853 / 1,014 / 3,163, 5 rows 1,150..2,000 / 1,150..2,000 / 1,150..2,000, left 6,703 / 0 / 2,013: the bytes chain as zenoh-pico's slice and bytes, the door a type mapping) and advanced (gap 5,517 / 0 / 0, 3 rows, left 3,641 / 0 / 0: its cache and its sequence state rows of the entity it serves).

A folded row's estimate counts what its own design read; two rows may read one body, so the
folded columns can overcount (the group's do: 25,500 against a gap of 22,954). The ONE row's part
is the floor of what the replacement deletes past them; its step's spike reads it.

### 5.3 RAM, per entity

Read from `docs/size/win-budget/heap.md` section 5 (2026-11-26, the arena's rows by
`ArenaPlan::reserved`), which predates several landings; re-read by the arena's row report
(heap.md cell M1) before each entity's step lands, and judged there. zenoh-pico's per-peer
record is read off `transport.h:50-132` and is an estimate (64-bit, not compiled). "e" marks
an estimate.

| entity | now (heap.md 5) | zenoh-pico | after (one owner) |
|---|---|---|---|
| link, per face | face row 560 + link cell 608 + link halves 1,920 + gates and actions 288 + held face 32 = 3,408 | one peer record, about 270 to 340 e, its flow buffer while a batch is partial | one `Peer` row: 384 e (heap.md's face row target) + 32 of the held face; no link cell, no halves |
| declaration, per entity | the entity's place 240 to 264 + its slot-table row | one rc'd record, about 100 e | one relation row, 64 e; the door's block the handle (0 beside the row) |
| query, per get | 96 + legs 3 x 32 per face | one pending query record | 96 + 32 per face asked e (heap.md) |
| session | engine state 4,128 + runtime state 6,080 + handle 568 | `_z_session_t` | 1,024 + 320 + 128 e (heap.md 5.7) |

No step may raise RAM; a step that moves a field from one holder to the owner deletes the other
copy in the same step.

## 6. The migration

### 6.0 The steps by bytes, across the axes

Each step takes one entity through every axis it has over, as one step: the link's drive and its
owner are one step, not two. The order is the step's over in the three cases together. The axis
columns are the api image's over by axis (1 / 2 / 3 / 4 / 5).

| order | entity | carried by | axes | api by axis | over api / client / peer | sum |
|---:|---|---|---|---|---|---:|
| 1 | link | `ONE-link` | 1 + 2 (+5): the peer one row read by one loop | 25,250 / 29,070 / -197 / -48 / 901 | 54,976 / 22,370 / 39,546 | 116,892 |
| 2 | decl | `ONE-decl` | 1 + 5 + 4: the relation's row, one judgment, its declaration written in place | 21,399 / -592 / 2,893 / 5,531 / 5,471 | 34,702 / 22,893 / 23,114 | 80,709 |
| 3 | put | `ONE-put` | 4 (+3): the put written in place by one writer | 882 / 2,214 / 2,367 / 22,536 / 0 | 27,999 / 11,201 / 12,274 | 51,474 |
| 4 | group | `ONE-group` | 1: a peer row of kind group; the scout its read | 25,356 / 329 / 1,832 / 819 / 0 | 28,336 / -398 / 5,063 | 33,001 |
| 5 | session | `ONE-session` | 1: the core's state the one session | 14,269 / -2,665 / 1,947 / 1,849 / 0 | 15,400 / 5,614 / 8,215 | 29,229 |
| 6 | value | the doors lane's rows (`BW-*`, `left-doors-small`) | 3: the bytes chain as zenoh-pico's slice and bytes | -1,110 / 503 / 11,614 / 99 / 0 | 11,106 / 7,112 / 7,889 | 26,107 |
| 7 | codec | the codec rows (`AX-8`, `AX-9`, `C2W`, `C9-fin-*`, `codec-*`) | 4: the generated codec read and written in place | 0 / 0 / 0 / 15,035 / 0 | 15,035 / 626 / 2,922 | 18,583 |
| 8 | query | `ONE-query` | 1 + 3: the pending get one row, the door's order and copies gone | 10,278 / 105 / 8,245 / 173 / 94 | 18,895 / -2,304 / -2,324 | 14,267 |
| 9 | rest | not a step: the bodies the entity rule left in `other` and `containers` | spread; each is read by the step whose caller it serves | 1,763 / 582 / 1,796 / 594 / 0 | 4,735 / 2,311 / 2,245 | 9,291 |
| 10 | sub | `ONE-sub` | 3 + 4: one walk, the sample handed as it lies | 470 / 164 / 1,901 / 2,259 / 0 | 4,794 / 1,560 / 2,684 | 9,038 |
| 11 | adv | not yet a row: `left-advanced`, `OL-8h`, `WS-4` carry part | 1 + 3: the advanced cache and the admin space rows of the entity they serve | 3,854 / 78 / 5,652 / 73 / 51 | 9,708 / -1,927 / -1,927 | 5,854 |
| 12 | interest | `ONE-interest` | 1: the told column one replay | 7,277 / 0 / 19 / 0 / 0 | 7,296 / -1,510 / -1,076 | 4,710 |
| | not assigned | (3.6) | | | -16,586 / -24,231 / -17,372 | |
| | **sum** | | | | 216,396 / 43,317 / 81,253 | |

### 6.1 The order: entity by entity, end to end

The order is the step's over in the three cases across its axes (section 6.0), largest first; an
entity is done when its owner is the only holder in every layer and the bodies its old holders
needed are gone. No step leaves an old holder beside the new one at its completion.

| order | row | entity | its own deletes, linked today (api / client / peer) | its own part (5.2), before its spike | the register rows it folds (owner `one-owner-1218`; a stopped lane's branch is taken by cherry-pick) |
|---:|---|---|---|---|---|
| 1 | `ONE-link` | link | 34,078 / 11,492 / 22,169 | 3,782 to 32,390 | `LG-1`, `LR-6`, `OI-Z2`, `OK-3a`, `OL-3b`, `OL-6a`, `OL-8b`, `OL-8f`, `OL-8g`, `PR-1`, `PR-2`, `RD-1-P2`, `RD-1`, `RXD-F1`, `S3-6-3`, `S3-6-4`, `WP-1`, `WP-6`, `WP-7`, `WS-2b`, `WW-E`, `WW-ROW`, `l3-K1`, `l3-W1-L4`, `l3-W1-L5`, `l3-W1-L6`, `l3-W1-L7a`, `l3-W1-L7b`, `l3-W2-PW2`, `l3-W2-a1`, `l3-W2-a2A`, `l3-W2`, `left-platform`, `left-read`, `left-reread`, `left-text`, `lopen-1`, `lopen-2`, `ltx-T1`, `ltx-T2` |
| 2 | `ONE-decl` | decl | 24,258 / 12,929 / 13,224 | 18,162 to 32,205 | `DT-5`, `DT-6`, `DT-7`, `DT-R`, `DT-U1`, `LG-2`, `OL-2a`, `OL-3e`, `left-matching`, `router-egress-one-form`, `g0l1` (its next step), the `decl-ult-1218` layer table's three proposals; the keyexpr's holders, `kx-M2` and `KH-2` |
| 3 | `ONE-put` | publisher | 9,708 / 6,850 / 4,431 | 4,099 to 11,669 | `OL-3a`, `OL-6b`, `OL-8d`, `OL-8d1`, `RXD-D1`, `S3-5b`, `S3-6-1b`, `TB-PUT-a3`, `TB-PUT-a4`, `TB-PUT`, `WP-4`, `ltx-S5r`, `ltx-T3` |
| 4 | `ONE-group` | group | 11,489 / 0 / 0 | 3,432 to 4,292 | `G0-L`, `G0-L2`, `G0-L3`, `G0-f`, `G0-g`, `G0-lt`, `G0-o`, `G0-r`, `G0-s1`, `G0-s1b`, `G0-s2`, `G0-s3`, `OL-6c` |
| 5 | `ONE-session` | session | 12,414 / 5,468 / 8,302 | 2,371 to 10,857 | `OI-7`, `OI-8`, `OI-R2`, `PF-2`, `PF-4`, `cfg-L1`, `close-P1`, `irb-R2` |
| 6 | `ONE-query` | query | 22,105 / 0 / 0 | 8,000 | `AX-2b`, `AX-7`, `F5-1r`, `F5-2g`, `F5-2r`, `F5-2t`, `F5-4`, `F5-6`, `F5-7`, `F5-8`, `GO-3`, `S4-query`, `qa-Q5a`, `qa-Q5b` |
| 7 | `ONE-sub` | subscriber | 2,610 / 1,520 / 1,574 | withdrawn |  |
| 8 | `ONE-interest` | interest | 9,099 / 2,951 / 3,250 | 8,485 | `S4-liveliness` |

The codec (+18,583) is not an entity: it is the rule that the wire is read and written in place,
carried by the codec lanes' rows (`AX-8`, `AX-9`, `C2W`, `C9-fin-b`, `C9-fin-c`, `codec-C8`, `codec-rx-C2`, `codec-tx-W`). The value
types of the door (+12,030) are the doors lane's rows (`BW-2`, `BW-3`, `BW-4`, `left-doors-small`, `BW-*` measured on
`bw-land-1218`). Scout (+10,267) is a read of the group's peer row (`WW-S`) and lands with `ONE-group`; its rows
(`OL-8i`, `WP-8`, `WP-9`, `WS-3`, `WW-S`, `left-scouting`) are folded into it.

Each folded row lands as a step of its entity's replacement and is judged with it at the
entity's completion; its own estimate stays in its row. The ONE row's own part is what the
folded rows' low estimates leave of the gap (5.2).

### 6.2 What each row deletes

- `ONE-link`: `DirectFace`, `DirectRows`, `RowSession`, `RowRead`, `RowSite`, `FaceRecord`, `PlacedWire`, `FaceWire`, `FacePlace`, `FaceUp`, `FaceRow`, `TransportState`, `LinkPlace::link`, `SessionLinks::begin_initiator_for`, `SessionState::look`, `Session::accept_links`, `Session::open_links`, `Session::begin_handshake`, `Session::seat_wait`, `Session::pump`, `Session::engine_of`, `StreamFlow::receive`, `SessionLinkActions::dispatch_network_message_in`: 34,078 / 11,492 / 22,169 B linked today (api / client / peer).
- `ONE-decl`: `SessionTables::declare`, `Session::declare_row`, `SessionTables::undeclare`, `SlotObserverOf::dispatch_declare_record`, `admit_to`, `SessionTables::admit_listener`, `DirectSink::declare`, `Session::undeclare_row_as`, `EntityHandle`, `RowRecord`: 24,258 / 12,929 / 13,224 B linked today (api / client / peer).
- `ONE-put`: `batch_door`, `Session::call_pinned`, `write_family`, `Session::pin_walk`, `SendParts::of`, `PlaceState::send_batch`, `Session::put_on_dial`: 9,708 / 6,850 / 4,431 B linked today (api / client / peer).
- `ONE-session`: `Session::assemble`, `place_session`, `Session::close`, `PicoSessionHandle`, `EngineState`: 12,414 / 5,468 / 8,302 B linked today (api / client / peer).
- `ONE-group`: `StepReads::take`, `Session::group_life`, `DirectSink::retract_member`, `MulticastDispatcher::meet_join_seated`, `Session::next_group_member`, `GroupNotes::tell_member`: 11,489 / 0 / 0 B linked today (api / client / peer).
- `ONE-query`: `Session::get_on`, `order_get`, `Session::hand_reply`, `send_reply`, `Session::retire_gets_by`, `Session::reply_query`, `z_owned_query_t::keep_copy`, `Session::run_peer_queryable`, `SessionTables::take_get`, `DirectSink::request`, `SessionTables::settle_leg`: 22,105 / 0 / 0 B linked today (api / client / peer).
- `ONE-sub`: withdrawn. Read line by line against zenoh-pico's
  (`vendor/zenoh-pico/src/session/subscription.c` @ `z_result_t _z_trigger_subscriptions_impl(`),
  the hand-out of the four judged images is one walk already: the key resolved and the rows
  reached pinned under the lock into a room on the stack (`Session::pin_walk`), where zenoh-pico
  takes a counted list on the heap; the lock let go and each subscriber called
  (`Session::call_pinned`) with the one sample lent where its frame lies, where zenoh-pico moves
  the decoded body into a sample and copies it for every subscriber but the last. No image builds
  the hand-out apart from the lock or the runs (`wz_pushes_apart`, `wz_push_runs`), and the C
  library lends only (`rx-lent-only`), so no owned projection is built either.
  `docs/size/steps/deliver-one-hand-out.md` reads the same. Three of the four bodies the row
  named are other entities' work: `read_control_in_place` (2,163 / 1,336 / 1,972) reads the
  control messages of a link, no sample (`ONE-link`); `SubscriberPlace::write_listener`
  (556 / 489 / 489) is the declaration's one write, under zenoh-pico's already (`ONE-decl`);
  `SampleParts::write_kept` (1,179 / 1,106 / 1,106) is the kept copy of a sample, the value's
  (`ONE-value-1` closed it). With those, `push_face` and `string_array_push` taken out, the
  subscriber reads 7,043 / 4,245 / 4,792 against 5,041 / 4,633 / 4,633: the client under its
  target, the peer 159 over. The api image's over is what its build adds:
  the deliveries' bodies of a build with threads (774 B) are kept by `deliver-one-hand-out.md`
  3.4, and `Session::hand_lent_push_held` reads 2,046 B against the client's 1,621 (explain
  lines of 2026-12-21): the payload's share of its receive buffer where the count is atomic
  (`multi-thread`, +173), the source info and the echo of the session's own sample
  (`unstable-api`, +216), the Put and Del a Request carries (+98), the frame those add (+108),
  less what the client inlines that the api image calls (-322), and the key's and the plan's
  lines (+152). zenoh-pico does each of that work in bodies of its own (the payload slice's count,
  `_z_source_info_decode`, the Request's Put in `src/session/rx.c`), so none is a body to delete.
- `ONE-interest`: `Telling::read_row`, `tell_rows`, `send_change`, `Replays::transfer`, `retracted`, `write_end`: 9,099 / 2,951 / 3,250 B linked today (api / client / peer) (the api image only: the client and the peer are
  under zenoh-pico's interest bytes already).
- `ONE-value-1`: `Moved`, `Flat`, `read_moved_bytes`, `Moved::joined_for_send` (259 / 259 / 259 B). The
  owners of a value are the forms the pico door holds it in already, `ByteBuf`, `Block` and
  `EncodingState` of wz-capi-pico, and no form of the core's is made: zenoh-pico's `_z_bytes_t` is
  the door's own form too. Every door that sends takes a moved payload by one body
  (`bytes::take_moved_bytes`): the caller's as it is, a borrow as a payload that lends the same
  bytes and holds no block, so letting it go lets go of none, and a chain joined. The entity stays
  RED: `Reservation`, `HeldEncoding`, `SampleParts` and `EscapedParts` are forms of it still, and
  wz-capi-c's `BytesState` stays, as the packaged library does not link it. What each of them links
  in the api image, by the lines of its own bodies and of those that use it, is the most its
  removal can take:

  | form | its own bodies | its users | verdict |
  |---|---:|---:|---|
  | `BytesState` | 0 | 0 | closed: the packaged library does not link it |
  | `Reservation` | 0 | 0 | closed: the api image links none of it |
  | `HeldEncoding` | 66 | 374 | closed: the users keep their work without it |
  | `SampleParts` | 1,087 | 191 | closed with `EscapedParts`, below |
  | `EscapedParts` | 642 | 0 | closed: one body laying the bytes of both took 176 B off the api image and put 128 B on the nostd one |

  The two lay their bytes through one body already (`Block::laid`). What is left apart is the
  lending of the parts before it, which the nostd image has one caller of, and the reading of them
  after it: a sample's payload may lie in a shared receive buffer and its timestamp is a part, a
  query has its parameters. The parts of a reply lent for its call are laid by the same body, so a
  kept sample and a lent reply have no laying left to share either: choosing which parts to lay
  moves into `Block::laid` and comes back as its bytes. A step here has to take work off one
  of the callers, not join them.

  Left for the advanced subscriber's own step, as zenoh-pico's api comparison is judged on the
  rest first: `read_head` 431, `write_head` 412, `WalkedSample::view_over` 345, `of_reply` 285 and
  `of` 235 write one sample in three forms, 1,708 B against the 793 B of `_z_sample_copy`,
  `_z_sample_move` and `_z_sample_duplicate`.

A type in a list (`DirectFace`, `LinkSupervisor`, `FacePlace`) is the holder deleted with every
body that is its own; its bytes are those of its named bodies, and the bodies inlined into its
callers are counted there.

### 6.3 Each row's steps

Each row's first step is its spike (the ruling of 2026-12-18): one small monomorphic commit of
the owner's new path for one case, no `dyn`, no closure, no split helper, measured by the
coordinating session on every image before the next step. Then the steps go holder by holder,
each deleting one holder in every layer it leaves:

1. **ONE-link-1, the spike**: the client's dial-role peer as one `Peer` row read by one body, in
   the shape of `_zp_unicast_read` (`read.c`): the socket's bytes into the session's read
   buffer by the link's flow, the batch decoded where it lies, each network message handed to the
   session's one dispatcher, the received flag the lease reads set; on pico-client-coop-nostd,
   where one peer and no listener make the shape smallest. The bodies the spike's path replaces in
   that image: `StreamFlow::receive` (3,571), `SessionState::look` (1,581), `Session::seat_wait`
   (976), `LinkPlace::link` (1,028), `SessionLinkActions::dispatch_network_message_in` (1,050),
   `Session::pump` (251). zenoh-pico's same path: `_zp_unicast_read` 285,
   `_z_unicast_client_read` 264, `_z_unicast_process_messages` 334, `_z_unicast_recv_t_msg`
   377, `_z_link_recv_t_msg` and its flows 524, `_z_unicast_update_rx_buffer` 181
   (`ww-u-row.md` section 2), 2,089 B with the link's reads.
2. ONE-link-2: the face's number and life read off the `Peer` row alone: `FaceRecord`,
   `PlacedWire`, `FaceWire` and the runtime's view of the faces go.
3. ONE-link-3: the engine's `DirectFace` and its parts go: the read slot and the send part are
   the row's two fields under the session's lock (`WW-ROW`'s R3 and R4 land here).
4. ONE-link-4: the accept and the dial write the `Peer` row (`PF-4`, `WP-1`), and the
   listener's and the group's peers are rows of the same table (`ONE-group` follows).
5. ONE-link-5: the two charts one (`WW-E`), its deadlines the row's: `TransportTimers` goes.

`ONE-decl` goes the same way, with the lane that owns its bodies: the key's row the one holder
(the door and the engine keep its handle), one judgment and one write per declaration with the
undo one undeclaration, one retraction body; then the door's `EntityHandle` is the row's handle
and the engine's `RowRecord` and registry go. `ONE-put`, `ONE-query` and `ONE-session` follow
the same shape: the door's call parts and records go first (they are second copies with no
counterpart), then the engine's half of the operation, then the core's owner writes the message.
The steps 5 to 8 of `ONE-session`, with their readings by line and their probes, are in
`one-session-open.md`.

### 6.4 Shapes measured and closed

Each is a delete that made the api image larger, read against the commit before it:

- `TakenGet::more` folded into the take's cursor, which the last take leaves past every row: +16 B.
  The flag is read once, beside the take; the cursor is written back through its reference.
- `Session::hand_ended_gets` folded into `Session::end_gets`, out of line, so no caller tests for an
  ended get: +176 B.
- the copy of a held reply's runs written in the loop that keeps them: +624 B against the same loop
  calling one body, as the six turns of the loop are written out.

## 7. What is not known

- Every "now" byte is a linked byte of 2026-12-18; every "new" byte is an estimate until each
  row's spike is measured on the four images.
- The RAM column is heap.md's reading of 2026-11-26 and must be read again (cell M1) before the
  first step that moves a field.
- The api image's itemized features were probed by name (section 3.5); a row's step reads the
  build forms its holders' fields stand behind before it deletes one.
