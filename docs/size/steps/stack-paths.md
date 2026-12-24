# The stack of a put, a get and a read: the pin's room and the send's layers (replacement ST)

Status: design, 2026-12-21, lane `stack-paths-1221`. Replacement ST, steps ST-1 to ST-3
(`deploy/size-steps/register/ST-*.toml`). Kind: a structural replacement, judged at its
completion (section 5). Figures are marked **M** where they are a reading of a measured run,
**R** where read from the code at origin/main `314b44a7cc`, and **E** where estimated.

## 0. The cell

The main session's scoreboard of 2026-12-21 reads the stack of the package form, multi-threaded
on both sides, x86_64, as lost. No lane held it. This note reads where the depth of the
operations the DLL serves goes, put, get and the read of a link, against zenoh-pico's same paths
(`_z_write` to `_z_send_n_msg`, `_zp_unicast_read` to `_z_handle_network_message`).

## 1. How it was read

- The run: the comparison of instruction counts (`scripts/pico-compare.sh opprofile`) of tree
  `38a6bd7111` on one machine, both libraries multi-threaded, its callgrind files kept. Each
  operation was run at two counts (put 2,000 and 12,000, get 400 and 1,200); a call edge whose
  count grows with the operations is one the operation takes, so the graph read is the edges
  whose count differs between the two runs, which leaves the open, the close and the handshake
  out. **M**
- The frames: each function's prologue in the very library the run measured (its `.so` kept
  beside the run), read as `stack_frame_gate.prologue_frames` reads one: the registers pushed and
  the `sub` of `rsp`. zenoh-pico's are read in a build of its pinned source on this machine,
  whose bytes differ from the run's (a build path), so they are **M** of the same source.
- The depth of a path: the deepest chain of the edges read, each function's frame and its return
  address (8 B), the program's callbacks counted 0. Only the library's frames count.
- A step's tip is read again by the main session (`capability_cost_gate.py --frames` and an
  opprofile run); its figures go in its row.

## 2. The paths

| path | wz bytes (frames) | zenoh-pico bytes (frames) | wz / pico |
|---|---:|---:|---:|
| put, the caller | 2,584 (16) | 1,416 (12) | 1.82 |
| get, the caller | 2,856 (13) | 1,536 (11) | 1.86 |
| a reply read, the read task | 3,928 (17) | 2,176 (16) | 1.81 |
| a query read and answered, the read task | 7,616 (27) | 3,376 (19) | 2.26 |

**M**. The chains, wz first:

- put: `z_publisher_put` 56, `write_family` 488, `publish_filtered` 56, `put_on_links` 376,
  `write_lane` 232, `FaceSite::lend` 72, `LinkLeg::send_on` 168,
  `SessionLinkActions::dispatch_network_message_in` 200, `TxRoute::push` 136,
  `PlaceState::push_within` 248, `send_batch` 8, `commit_record` 24, `tx_slot_send` 0 and 232,
  `hand_over` 104, `PosixTcpSocket::write` 56. zenoh-pico: `z_publisher_put` 0,
  `_z_publisher_put_impl` 120, `_z_write` 456, `_z_send_n_msg` 72,
  `_z_transport_tx_send_n_msg` 264, then the encoders (`_z_push_encode` 56 to
  `_z_wbuf_write_bytes` 136).
- a query read and answered: `pump` 216, `row_turn` 152, `walk_read` 184, `take_held` 152,
  `StreamFlow::receive` 456, `walk_lent` 184, `lend_view::<RequestRead>` 856,
  `DirectSink::request` 1,496, `call_pinned` 792, `run_peer_queryable` 648, the callback, then
  `send_reply` 696, `write_at_query_place` 120, `Answer::send_to` 24, `dispatch_reply_parts` 200,
  `dispatch_network_message_in` 200 and the put's send from `TxRoute::push` down. zenoh-pico:
  `_zp_unicast_read_task_fn` 184, `_z_unicast_process_messages` 328,
  `_z_unicast_handle_transport_message` 24, `_z_unicast_handle_frame` 408 (the message decoded
  in it), `_z_handle_network_message` 104, `_z_handle_request` 584, `_z_trigger_queryables` 216,
  the callback, `z_query_reply` 104, `_z_send_reply` 456, `_z_send_n_msg` 72 and the send.

## 3. The largest frames on the paths

| # | wz frame | bytes | zenoh-pico's counterpart | bytes | the body to cut | step |
|---:|---|---:|---|---:|---|---|
| 1 | `DirectSink::request` | 1,496 | `_z_handle_request` | 584 | the pin's room (section 4.1) in its frame, with the pinned query beside it | ST-1 |
| 2 | `lend_view::<RequestRead>` | 856 | `_z_unicast_handle_frame` (decode) | 408 | the request's view held by value while it is handed | ST-3's reading |
| 3 | `call_pinned` | 792 | `_z_trigger_queryables` | 216 | the marshals of every kind's call in one body | ST-2 |
| 4 | `send_reply` | 696 | `z_query_reply` and `_z_send_reply` | 104 and 456 | the reply's parts staged before the send | ST-3's reading |
| 5 | `run_peer_queryable` | 648 | inside `_z_trigger_queryables` | - | the query marshalled for the callback | ST-2 |
| 6 | `order_get` | 600 | `z_get` and `z_get_with_parameters_substr` | 40 and 152 | the get's options read whole | ST-3's reading |
| 7 | `retire_gets_by` | 568 | `_z_trigger_reply_final` and `_z_unregister_pending_query` | 8 and 152 | the ended get's callback taken in its frame | ST-2 |
| 8 | `issue_order` | 520 | `_z_query` | 568 | none: under its counterpart | - |
| 9 | `marshal_reply` | 520 | `_z_trigger_query_reply_partial_inner` | 648 | none: under its counterpart | - |
| 10 | `write_family` | 488 | `_z_publisher_put_impl` | 120 | the put's options and key read in the door's frame | ST-3's reading |

Beside them `pin_and_call` 936 **M**, the one body every sample, token and verdict is handed
through, on the path of a sample read (not one of the four runs above), holds the same room.

## 4. The steps

### 4.1 ST-1: the pin's room a chunk, the walk fenced

Taken into ST-8g (`open-in-place.md` section 8), where session 2's query answered is the cell.

What is there **R**:

- `PinnedRoom` (`crates/wz-session-core/src/session_tables.rs` @ `pub type PinnedRoom`) is
  sized by the most rows of one kind the table holds, so one pin takes every row a record
  reaches: 100 rows, 808 B, made in the frame of every delivery (`DirectSink::request` through
  `hand_query`, `pin_and_call`, `hand_own_get`, the push's receive).
- A pin already stops where the room is full and the walk goes on from there
  (`PinnedFanOut`'s `next` and `PinReach::resume_at`; the fan's loop returns `Some(false)` at
  `calls.room_left() == 0`), and `call_pinned` pins again a walk that was not whole. So the room
  holding every row is a choice of size, not of behaviour.
- Rows taken by a later pin are the rows that stand then: a row a callback declared while the
  first pin's calls ran is reached by a later pin, where zenoh-pico's walk of the infos it took
  under its lock does not reach it (`vendor/zenoh-pico/src/session/queryable.c` @
  `_z_session_queryable_get_infos(zn, &qle_infos, q_key, peer)`). With 100 rows this is reached
  only past 100 rows.

What it becomes: the room holds a chunk of rows (8, 80 B **E**), and the walk keeps the entity
id the table would hand next at its first pin; a later pin passes every row whose id is at or
past it (entity ids are handed in order, `EntityIds`). The walk then reaches what the first pin
saw, as zenoh-pico's does, at any count of rows.

Deleted: the room's bound read off the kinds of rows (the `most` block of `PinnedRoom`).
Frames **E**: `DirectSink::request` 1,496 to about 770, `pin_and_call` 936 to about 210, the
query read 7,616 to about 6,890. Image: the room's size is data to the walk, so about 0; the
fence adds a compare a row (+16 to +64 B **E**).

Tests: a walk over more rows than a chunk reaches each once and in order; a row declared by a
callback of the first chunk is not reached by the record that callback was handed; one
undeclared meanwhile is not handed; the full-room reply test (`a_reply_admitted_inside_a_full_rooms_call_reaches_its_get`)
over the chunk.

### 4.2 ST-2: each kind's call by its own body

Taken into ST-8h (`open-in-place.md` section 8).

What is there **R**: `call_pinned` (`crates/wz-capi-coop/src/engine/pinned.rs` @
`pub(super) fn call_pinned`) is the one hand-out of every kind; the sample's, the matching
verdict's and the token's marshals are inlined in it, the reply's (`marshal_reply`) and the
query's (`run_peer_queryable`) are out of line, and its frame is 792 B **M**. zenoh-pico has a
body a kind: `_z_trigger_subscriptions_impl` 696, `_z_trigger_queryables` 216,
`_z_trigger_query_reply_partial_inner` 648.

What it becomes: the walk's match calls one body for each kind of call, made for that kind, so
`call_pinned`'s frame is the walk's and a path carries one kind's room. Not an attribute on
each arm: each kind's call is one body that every source of that kind reaches. Deleted: the
kinds' arms inlined in `call_pinned`. The frame of each body is read at the step's build (the
main session's `--frames`) before the step lands; target `call_pinned` at most 216 and each
kind's body at most its zenoh-pico counterpart **E**.

### 4.3 ST-3: the send's layers to zenoh-pico's four

The layers from `Answer::send_to` down are LC-7's (`send_on_place`); a reply's link write kept
off the receive's frames is ST-8i (`open-in-place.md` section 8).

What is there **M**: from the door to the socket a put passes 14 frames (section 2), a reply
16; zenoh-pico passes `_z_write`, `_z_send_n_msg`, `_z_transport_tx_send_n_msg` and the
link's send. A frame costs its return address and its pushed registers, about 64 B, before any
local. Seen on the paths: a message whose route the caller knows is handed to the generic
dispatch of a network message (`dispatch_network_message_in`, 200) and from it to the route
(`TxRoute::push`, 136), and a reply passes two such dispatches (`dispatch_reply_parts` 200,
then `dispatch_network_message_in` 200); the stream's send is the link body's forward and the
stream's (`tx_slot_send` 0 and 232) and then `hand_over` 104.

What it becomes: layers taken out, none added: each step deletes a layer the send passes and
calls the one below it from the one above. Which layers go, with the bytes of each and the code
each deletes, is this section's reading, written with its completion table before ST-3's first
step (the owner's ruling of 2026-12-18). Target: from the door to the socket at most zenoh-pico's
depth from `_z_write` down (1,280 **M**).

### 4.4 ST-4: the open's values made where the session keeps them

The deepest call of a session in the multi-threaded form is its open, not a put, a get or a read
(the deterministic simulator's stack sites, both sessions alike): `z_open` > `open_of` >
`place_session` 6,496 B (`Session::assemble_timed` inlined) > `Session::assemble` 2,672 B
(`lend_session` inlined) > `OpenEndpoints::admit` 96 > `walk` 160 > the admit closure 816
(`admit_text`, `row_text` inlined) > `locator_text::endpoint_extent` 1,056 >
`read_link_config` 672, 11,976 B; `place_session` and `assemble` are 76% of it. The library
compared in the cell peaks at 2,952 B and 3,720 B on its program thread, at a put and a declare.
zenoh-pico's open is a chain of small frames that read the config where it lies and open the
transport into the session it was handed: `z_open` 128 B, `_z_open` 208 B,
`_z_open_locators_client` 160 B, `_z_open_connect_locator` 160 B.

`place_session`'s frame, read from the disassembly of the same form's library (a build whose
`place_session` has the measured one's code size, 0x4450 B): 0x19a8 B of locals and 56 B of
saved registers and return address, 6,624 B. The open's reading (`read_open`) is inlined into it,
so one slot of the frame holds the reading's values first and the links after.

| offset | B | what the frame holds | source |
|---|---:|---|---|
| 0x0000 | 992 | spills and small locals of the reading: flags, the zid, the parts of the TLS config | `session.rs` `place_session`, `read_open` |
| 0x03e0 | 224 | the answer of `Session::assemble` (`Result<EngineHold, OpenError>`) | `let assembled = Engine::assemble_timed(` |
| 0x04c0 | 1,072 | the open's input (`OpenInput`, its `CoopConfig` whole), built as the argument | `wz_capi_coop::open_source::OpenInput {` |
| 0x08f0 | 80 | the policy, by value | `policy,` |
| 0x0940 | 256 | the dial endpoints' views the input points at | `unicast_endpoints(&dial_views, ...)` |
| 0x0a40 | 80 | the key ids, by value | `key_ids,` |
| 0x0a90 | 112 | the storage (`OpenStorage`), by value | `storage,` |
| 0x0b00 | 2,808 | **the links** (`EitherLinks<IpLinks, AppLinks>`), made by `session_links` into this frame and copied whole into the engine's place (`memcpy` of 0xaf8 B in `Session::assemble`) | `M::links(parts, &clock)` |
| 0x1600 | 632 | the reading's statements (`Stated::OPENING`), copied from a constant at entry and held to the end; its limits are handed to the input by address | `let mut stated = crate::config_limits::Stated::OPENING;` |
| 0x1878 | 224 | the links' sources (`LinkSources`) handed to `session_links` | `links: LinkSources {` |
| 0x1958 | 80 | the TLS of the links handed to `session_links` | `HostTls::from_session` |
| | 56 | saved registers and return address | |
| sum | 6,624 | | |

What the frame holds by value that the session keeps: the links, 2,808 B, built on the stack and
moved into the session's image, the pattern the open was written to avoid
(`Session::assemble`'s doc: "what is made here is moved once, into its field at the engine's
place"). 2,200 B of them are two tables of joined groups (`JoinedPorts`,
`group_transport.rs`): 11 places (`MAX_TASKS`) of 100 B each (a group endpoint's text of
`MAX_GROUP_ENDPOINT_LEN` 96 B, its length and its port), one in `HostGroups` (`ports`,
`GROUP_FACES` places) and one in `AppLinks` (`joined`), held whole by a session that joins no
group. The rest of the frame is the reading's: the statements (632 B) and the input (1,072 B).

The links are made before the session's image is taken because the plan that sizes the image
reads them (`link_cells`, `links_take_cells`, `link_cell_bytes`, `program_queues`, which the
links of either stack answer at run time), and the lend that follows lends them the arena's
buffers, cells, wake, ports and groups by `&mut`; only then are they moved into the supervisor
(`LinkSupervisor::init_at`). So the steps first take the joined groups' tables out of the links
(the session already holds a row for each group, with its endpoint),
then make the links at their place once the plan no longer reads them, then read the open's
input where it lies.

The structure, each a step that lands alone:

| step | change | deletes | `place_session` after |
|---|---|---|---:|
| ST-4a | the port each group was joined on kept in the session's own row of the group, beside the endpoint the row already holds, and what the rows say of the group handed to the stack at each join as one concrete value (`JoinedGroup`, no trait object), so the links hold no table and no copy of an endpoint's text | the two inline `JoinedPorts` tables (`HostGroups::ports`, `AppLinks::joined`), their copies at each builder step, and the table's lookup and keep bodies | 4,424 |
| ST-4b | the links made where the engine keeps them: the plan reads the links' shape off their parts (`LinksShape`, the chosen stack's type's constants), the image is taken, and the maker writes the links at their place in the engine's supervisor (`LinksAt`, `MakeLinks::links` handed the place) and the lend lends them there | the links' slot in `place_session` (608 B after ST-4a) and the copy into the engine's place (`memcpy` of 0xaf8 B, 0x260 B after ST-4a) | 3,816 |
| ST-4c | the reading's statements read where the config holds them, not copied at entry | the 632 B copy | 3,184 |
| ST-4d | the open's input lent to `Session::assemble` (`&mut OpenInput`), its config read in place and written once into the engine | the input handed by value, and its copy in `assemble`'s frame | 3,184 |

Targets, by case: in the multi-threaded form of the cell, the open's chain from 11,976 B to at
most 7,800 B after ST-4d (`place_session` 3,184 B, `Session::assemble` under 1,700 B), and then
at or under the compared library's program-thread peak, 2,952 B (s1) and 3,720 B (s2), with the
endpoint walk (`endpoint_extent` 1,056 B and `read_link_config` 672 B) read line by line and
taken into this replacement where it too holds a value it hands on; in `pico-peer-coop` and
`pico-api-coop-nostd`, the open's frames read at each step's build, none larger than before.
Each step is measured by the four images of the size verdict and the open's stack peak.

### 4.5 RL-10e: a declaration told on the frames its telling needs

The deepest chain under a session's entity calls is a declaration told to a face, 4,536 B in the
single-threaded package form **M** (10b58cbeeeb), where the compared library's whole session peaks at
3,224 B in the same run. Three of its frames held what the send under them has no use for:

| frame | B **M** | what the send stood on | where it goes |
|---|---:|---|---|
| `Session::declare_row` | 928 | the values the declaration was decided in | `decided_apart`, a frame that has returned before a face is told |
| `write_face` | 736 | the walk of what the face is owed, inlined | `first_retraction` and `next_untold`, out of line, returned before the change is sent |
| `send_change` | 464 | the buffer of a retraction's named key, about 264 | `write_retraction`, which alone writes it |
| `AppTransport::send_once` | 240 | what an answer leaves due, the close's words among it | `perform`, entered on a failure alone |

The frames of the push under it (`push_within`, `TxRoute::push`, `dispatch_network_message_in`,
640 B together) are LC-9's. Where a declaration is told as it is decided (`wz_told_at_once`) the
telling stands inside the decision and nothing of the first row moves.

The estimate was 1,200 B less, to about 3,300: this step alone does not bring the chain under the
compared library's peak. Measured, the entities' peak of the session that listens is 4,072 **M**
(4,536), and the chain under it is no longer the telling but what the session hears, which is not
this step's. The rest of the telling is LC-9's and `tell_owing`'s own frame, 432 B **M**.

Frames of their own cost calls, and the first form of the step made a declaration dearer by 190
instructions **M**. They were paid for with what the telling worked out twice. Every write of what a
face is owed walked all the entities told, looking for one a change had withdrawn; a withdrawal is now
marked where it is made, and the walk is made while the mark stands. A write that finds nothing more
asked for a walk to learn so; it reads the marks first. A face found to owe was asked again before it
was told. The register's row has what each cell reads.

## 5. Completion

- every path of section 2, read the same way, at or under zenoh-pico's: put 1,416, get 1,536,
  a reply read 2,176, a query read and answered 3,376;
- the room's bound by the kinds of rows is gone, and no layer ST-3 takes out is left beside
  its replacement;
- the four images of the size verdict do not grow over the replacement, and RAM does not grow;
- every step's tests green, its deltas in its row.

## 6. Questions

- **Q1** (main session): the frames of zenoh-pico's side from the run's own library, where its
  bytes are kept.
