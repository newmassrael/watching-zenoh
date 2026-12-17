# The peer and the client in one form

The `pico-peer-coop` image is 48,496 B over `pico-client-coop-nostd` (227,941 against 179,445,
the size ledger's frames of 2026-12-15). This note reads that difference by layer, says which part
is work only a session that listens has to do and which part is a second body of work the client
also does, and states the replacement: one body for each duty, the faces a table whose row count is
data, the client that table of one. Each step below is held to two figures: the client's image does
not grow, and the peer's falls by what the step deletes.

## 1. The difference, by layer

Each byte of both images is owned by the innermost frame that covers it; the difference of the
two owners' sums is read per source file and function, then put in a layer by what the function
does. A sixth of the bytes are owned by the standard library's inlined generics (`ptr::write`,
drop glue, `Result`'s `?`, checked arithmetic: 12,673 B in all, no one body over 1,002 B); they
are copies made where the layers' bodies call them, so each layer is read with its share of them
(the layers' own bytes times 48,496 / 35,823).

| layer | own, B | with its share, B | what it is | kind |
|---|---:|---:|---|---|
| faces' tables | 7,229 | 9,787 | the pools of what the peers write and their lent ids (`row_pool` 1,675, `bounded` 946, `slot_map` 414, `face_table` 288, `placed_rows` 134), the add of a face beside the dial role's (`faces_added` 1,078, the face table's part of `faces.rs` 1,491), the registry's split and the open's assembly (`registry` 298, `assemble` and `hold_made` 258, `arena` 219, `open/region` 153) | form, and the add of a face: contract |
| scout | 6,989 | 9,462 | the scout door the peer's case builds and the client's does not (`z_scout`, `scout_for`, the scout port, the hello table, the interfaces' enumeration, the multicast socket, the hello codecs) | the two cases' features, not a peer's duty |
| listen | 5,188 | 7,023 | the listener's port, its retry and refusal, the accept, the endpoint and address texts (`faces.rs` 1,013, `stream` 693, `direct.rs`' accept 654, `ip_stack` 518, `address_text` 480, `engine.rs`' ports 462, `net` 395, `faces/ports` 375, `locator_text` 205) | contract in a larger form |
| fan-out | 4,725 | 6,397 | a put written on each face (`session_actions`' `send_push_at` 485 and `push_as` 242, `push/put`' `send_on_links`, `put_leg`, `fan_out_unheld`, `decide_alone` 680, `send_place` 476, the codec's second inlined writer 871) | form |
| read | 4,113 | 5,568 | the look and the pass over several faces (`direct.rs` 1,655, `faces.rs` 687, `look_up` 534, `once_rows` 457, `faces/wait` 414) | form |
| other | 3,678 | 4,979 | unread: `engine.rs` 502, `string_array` 243, the session machine 344, the extensions' admit and chain 230, the replay to a new face 110, and a tail under 100 B each | to read |
| accepting handshake | 2,725 | 3,689 | the accepting role's records and life (`link_life` 653, `link/records` 642), the handshake's parts (`handshake_encode` 585), the open of a session of several faces (`wz-capi-pico` `session.rs` 498), admission (`drive` 251) | contract |
| lock | 1,176 | 1,592 | the host's lock and its atomics (`wz-host-sync` 724, `atomic` 569) | the cases' threading, to confirm |

The floor no form removes is the work zenoh-pico's own peer does over its client: its peer step,
3,792 B (`docs/size/steps/peer-rows.md` section 8.1), and its scout, 4,850 B (section 8.3).

## 2. The one form

A duty the client does once and the peer does for each face has, today, two bodies: the client's,
written for its one face, and the peer's, written for a table. The one form deletes the second
body: the peer runs the client's body over each row of the table, the client runs it over its one
row. It is not a specialisation of the peer's body for one face (that keeps two bodies and the
difference); it is the client's body made the only one, and it is a step only where the client's
image stays where it is.

Each step names the body it deletes and the body that remains, and is measured on the four
images before it is designed further.

| step | deletes | remains | with share, B (low to high) | assumption, and how it is measured |
|---|---|---|---:|---|
| O1 pools (refused) | none: the client keeps its inline peer tables, the peer its pools | two forms of the peer's side, the client's one peer inline | 0 (measured: the client grows) | the probe `pp-c-probe1b` put the client on pools of one face: `pico-client-coop-nostd` grew by 1,184 B (text 1,024), the observer's declare record (+746), the session's lend (+584) and the chain's lent slot (+208) against the inline table's apply (-519); the other three images did not move. The pools' one untyped core is larger in the client than its inline table, so the step is refused. |
| O2 one add | the peer's own path of a face dialled beside the others (`dial_face`, `dial_besides`, `besides_dialled`, `note_besides_up`) | the take of a place every face goes through, the dial role's at the open | 1,100 to 2,000 | the take of a face is contract (a client takes one, a peer many) and the client's own place of its dial role stays (`DialRolePlace`, which section 7.16 of `peer-rows.md` measured smaller); only the second path of a dialled face goes |
| O3 one pass | the look of several faces and its wait (`step_look`, `begin_look`, `session_turn`, `once_rows`, `faces/wait`) | one pass over the standing wait set, a row a face | 3,300 to 5,000 | the read lane's step (`l3-W1`) and the host's set (`WP-7`); the client's pass the same body over its one row |
| O4 one writer | the fan-out's own decide and legs (`send_on_links`, `put_leg`, `fan_out_unheld`, `decide_alone`), and what they inline into the session's actions (`send_push_at` and `push_as`, 727 B over the client's) | the client's writer of a put, walked over the faces it reaches | 3,200 to 5,100 | the client's put on its one link (`put_on_dial`) becomes the walk of one row; the walk is a loop the client pays once, to be measured |
| O5 port rows | the listener's own table, retry and refusal paths (`keep_listener`, `port_refused`, `listen_retrying`, `open_ports`, `faces/ports`), the address and endpoint texts the listener alone parses, the accepting role's own records | a port as a row kind of the one table, its step the accept; the accept and the dial one open of a link with the role a value | 3,200 to 5,900 | contract to the floor of zenoh-pico's peer step; the form above it goes |
| O6 lock | the host lock where the peer's case alone threads | none where the cases thread alike | 0 to 1,600 | the two cases' threading read first: a difference of the cases is not a layer |

Sum of O2 to O6: 10,800 to 19,600 B. Of the scout's bytes, the scout lane deletes the one reader
of a multicast locator (WS-2a, 256 B of its own here, about 350 B with its share) and the erasure
of the scout port's step (WS-3, not measured on this pair); the rest is the scout door the peer's
case alone builds, a difference of the cases' features, which O7 (section 5) reads against
zenoh-pico's scout. The other
4,979 B are to read before any is claimed. With every range at its top, about 19,950 B of the
48,496, against a floor of 8,642 B (zenoh-pico's peer and scout steps) that no form removes: 50 %
of what a form can remove at the top of the ranges, 28 % at their bottom.

## 3. What is not covered, and why it is said

The ranges do not cover most of the difference at their low end. The difference is spread thin:
no one body of the peer's own is over 500 B, a sixth of it is generic code inlined where the
bodies call it, and a third of it is work a listening session has to do. A step's low end is what
deleting its second body saves if only the bodies named go; its high end, if the inlined copies
they call go with them. Which end each step reaches is measured as it lands, and a step that does
not move the peer's image by its low end is read again before the next is designed.

## 4. Where each step is counted

The sessions area's design (`docs/size/win-design/sessions-one-layer.md`, steps OL-1 to OL-7)
deletes the same bodies on the `pico-api-coop-nostd` image. A step here is not added to its
estimate: it is the reading, on the peer's image, of what an OL step deletes there that only a
session of many faces holds, and the rule that the body kept is the client's.

| step | counted in | the part of it here |
|---|---|---|
| O1 pools (refused) | OL-2b, the remote job's match and hand-out (perf-rx) | none: the client's inline table is smaller than the pools in it, measured |
| O2 one add | OL-3, the open | the second path of a face dialled beside the others |
| O3 one pass | OL-3, the read (the read lane); `face_read`'s part moves with OL-6 | the look of several faces |
| O4 one writer | OL-3, the put (perf-tx); `send_place`'s part moves with OL-6 | the fan-out's own decide and legs |
| O5 port rows | OL-2d, the engine's row view, for the connectivity job, for the engine's ports and the accept; OL-7 for the address and endpoint texts | the runtime's listener and stream are the transport's and driver's areas, outside the sessions area |
| O6 lock | OL-5, the threadless image's atomics, counted only once its measurement finds the peer's image threadless | the host lock where the peer's case alone threads |
| scout | OL-7's WS-2a and WS-3 (`ws-text-scout`) | WS-2a: `parse_multicast_locator`, 256 B of its own on this pair; WS-3: the erasure of the scout port's step, not measured on this pair; the other 6,733 B of its own are O7 (section 5), the scout door the peer's case alone builds against zenoh-pico's |

## 5. O7: the peer case's scout against zenoh-pico's

The peer case builds the scout door and the client case does not, so the scout's bytes are the
scout's step on the peer case: 6,989 B of its own here, against zenoh-pico's scout step of 4,850 B
(`_z_scout_inner` 2,970 with its static helpers inlined, `z_scout` 533, `_z_scout_process_hello`
380; `docs/c-abi-migration/feat-conn-scout.md` section 1). That lane's SC1, SC3 and SC4 are landed;
what is left is read here body by body. Two parts are another lane's rows and are not counted in O7:
the one reader of a multicast locator (WS-2a, `ws-text-scout`: `parse_multicast_locator`, 256 B on
this pair) and the erasure of the scout port's step (WS-3, `ws-text-scout`: the forwards, the step's
closure and its vtable shim, measured 621 B on the API case and not on this pair). O7 is the other
6,733 B.

| work | wz on this pair, B (own) | zenoh-pico | wz-only layer | step |
|---|---:|---|---|---|
| the door: `z_scout`, the ask handed on, the hellos lent and kept | 1,175 (`wz-capi-pico` `scout.rs` 1,080: `scout_for` 168, `scout_lent` 104, `lend_hello` 83, `read` 79, `z_hello_locators` 60, `write_at` 59, `z_scout` 57, `keep_hello` 53, `lent` 52, `look_ask` 50; `scout_ask` 76; `hello.rs` 19) | `z_scout` 533, calling `_z_scout` on its thread | the scout config read and an ask built twice, by `z_scout` (`scout_for`) and by the open's lookup (`look_ask`, `ScoutAsk::under`); an owned hello's locators as an array of strings (SC7) | O7a, O7d |
| the window's loop over its sockets | 1,564 (`scout_port.rs` 1,105: `Scouting::step` 266, `Scouting::begin` 193, `run_on` 138, `PortPlace::open` 89, `Scouting::window` 78, `Taker::take` 72, `answered` 57, `PortPlace::send` 54, `PortPlace::beside` 51, `PortPlace::drain` 48, `PortPlace::close` 39; `wz-capi-coop` `scout.rs` 459, of it `members_walked` 245) | `_z_scout_inner`'s loop on the caller's thread | none as a layer: `z_scout` already runs the window on its caller's thread (`scout_once`, `run_on`), as `_z_scout_inner` does. The sockets reached through a port of erased calls (`LookupPort`, `PortPlace`, `Taker::take`) are WS-3's row; the re-ask windows (`Windows::again`, zenoh's doubling) serve the open's lookup, which a `z_scout` never asks | O7a |
| the window and its record of hellos | 1,305 (`hello_table` 771: `read_each` 181, `deliver_in_upstream_order` 177, `table` 71; `window` 274; `scouting_host` 154 after WS-2a; the scouting machine 106) | a `while` over the clock and `_z_scout_process_hello` 380, a hello pushed on a list | the hellos staged in chains and read back in another order to be delivered | O7b |
| the sockets and the interfaces | 1,794 (`interfaces` 899 over eight walks and lookups: `each_interface`, `interfaces_in`, `first_interface_in`, `walk_multicast_interfaces`, `multicast_interface_addresses`, `interface_named`, `index_of_name_bytes`, `interface_index`; `scouting` 383; `multicast` 255; `net/multicast` 220) | `_z_scout_init_links` and `_z_scout_open_link` inside `_z_scout_inner`: one walk of the iterator | the interfaces read by several walks where one walk opens each asker; the group socket and its options where the case builds `scout-group-socket` (row K1 of that lane, a switch off in the zenoh-pico preset) | O7c |
| the codecs of a Scout and a Hello | 878 (`scouting_hello` 244, `hello` 152, `locator` 146, `ext_entry` 158 with its `clone` 110, `scout` 75, `scouting_scout` 22, and 81 of `Option::map` over extension parts) | `_z_scout_recv`'s decode inside `_z_scout_inner` | a Hello's extensions copied (`ExtEntry::clone`); a Hello read through two readers (`hello::read` and `scouting_hello::read_with`) | O7e |

Steps, each held to the client's image unchanged (the client builds no scout):

| step | deletes | remains | own B (low to high) | assumption |
|---|---|---|---:|---|
| O7a one ask, one window form | the second read of the scout config and build of an ask (`look_ask` beside `scout_for`), and the re-ask arm of `Scouting::step` and `begin` in a build whose every scout asks once (`Windows::again` a type, not a value read at run time) | one builder of a `ScoutAsk` for the door and the lookup; the window's loop as it stands. It deletes none of WS-3's symbols (`LookupPort`, `PortPlace`, `Taker::take`) and changes none of their shapes, so it lands before or after WS-3 | 100 to 300 | the open's lookup is the other caller of the window: whether the peer case builds it with re-asking (`lookup-walk`) is read first; the first reading of this row, that the window ran as a port of the engine, was wrong: it already runs on the asker's thread |
| O7b hellos in arrival order | the staged chains and their reorder (`read_each`, `deliver_in_upstream_order`, `read_chains_by`, `stage`, `commit`) | a hello recorded where it is read, the table's one row each | 250 to 450 | the order zenoh-pico and upstream deliver hellos in is read first; if upstream's order is a contract of wz's, the step is the order kept by the record, not refused |
| O7c one walk of the interfaces | the walks past one (`interfaces_in`, `first_interface_in`, `walk_multicast_interfaces`, `multicast_interface_addresses`, `index_of_name_bytes`) | one walk that opens each asker as it reads an entry, zenoh-pico's `_z_udp_unicast_interface_iterator_next`; the members in fixed storage (SC5) | 350 to 700 | SC3's walk is the one kept; K1's group socket is counted only where the case builds it, read first |
| O7d an owned hello in one block | the array of strings a kept hello's locators are (`keep_hello`, `keep`, `lent`, `write_at`, `locator_bytes`) | one block of the hello's own: lengths and bytes (SC7) | 150 to 300 | SC7 as designed |
| O7e one reader of a Hello | the extensions' copy and the second reader | the hello read once in place | 150 to 300 | to be read in the generated codecs' callers |

O7: 1,000 to 2,050 B of its own, about 1,350 to 2,800 B with its share of the inlined library
code; its high end brings the scout to within about 1,900 B of its own of zenoh-pico's 4,850, the
remaining difference the window's machine (one machine for both engines, the SCE rule) and the
verdicts of row K2 where the case builds them.

## 6. Order

O1 was first, on its probe, and is refused: the client stays on its inline table, the peer on its
pools, and no later step assumes one form of the peer's side. O3 is the read lane's and lands with
it; O2 and O4 follow on the two tables as they are; O5 after the read lane's port rows; O6 when the cases'
threading is read.
