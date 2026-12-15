# The peer image against zenoh-pico's: every job at its bound, the peer step the accept alone (win-peer)

Status: design, 2026-12-16, lane win-peer. Nothing was built, run or measured by this lane. Every
byte figure is a reading named beside it or an estimate marked so. It applies
`docs/size/steps/size-steps.md` section 2 (each job bounded at zenoh-pico's same job) to the peer
image `pico-peer-coop` and takes `docs/size/steps/peer-proportion.md` and
`docs/size/steps/peer-rows.md` up to today's main; it changes neither. It writes no code: its
steps are owned by the lanes named in their rows, or listed in section 8 as having none.

## 1. The reading

The size register's rows of `pico-peer-coop` (`deploy/size_register.toml`, reading of
`59a1f16e3d`, zenoh-pico `6a881c21dad1`), by area. Since that reading the ledger counts the
engine's driver and transport modules in the area of their layer (`0a76673413`, the `rebased`
record of `deploy/size_ledger.json`), which moves bytes between three areas and not the image:

| area | wz | zenoh-pico | over | wz on the moved boundary | over there |
|---|---:|---:|---:|---:|---:|
| sessions | 73,505 | 29,888 | +43,617 | 61,451 | +31,563 |
| doors | 33,942 | 19,616 | +14,326 | 33,942 | +14,326 |
| transport | 29,037 | 16,863 | +12,174 | 38,610 | +21,747 |
| driver | 26,295 | 16,560 | +9,735 | 28,742 | +12,182 |
| codec | 37,248 | 35,547 | +1,701 | 37,248 | +1,701 |
| heap | 3,117 | 1,521 | +1,596 | 3,117 | +1,596 |
| keyexpr | 7,937 | 13,423 | -5,486 | 7,937 | -5,486 |
| language | 20,219 | 46,653 | -26,434 | 20,219 | -26,434 |
| **image** | **231,300** | **180,071** | **+51,229** | | |

The image is the client's plus what the `peer` step adds, on each side (the register's rows of
`pico-client-coop-nostd` at the same reading):

| | wz | zenoh-pico | over |
|---|---:|---:|---:|
| `pico-client-coop-nostd` | 182,415 | 171,429 | +10,986 |
| the `peer` step (peer less client) | 48,885 | 8,642 | +40,243 |
| `pico-peer-coop` | 231,300 | 180,071 | +51,229 |

So 79 percent of the peer image's excess is the step: the body that a build of many faces adds
over a build of one. The client's own excess is the other lanes' (section 3); the step is what this
note is about.

## 2. Method

- **A job is a family of the register** (`[[family]]`: the bodies that do one unit of work, named
  by pattern on both sides) **summed over the areas sessions, driver and transport.** The moved
  boundary of section 1 moves whole modules between these three areas, so a family's sum over them
  does not move with it, and a body is judged by its work wherever the ledger places it. Doors,
  codec, heap, key expressions and language are jobs of their own.
- **A job's bound is zenoh-pico's same job** (`docs/size/steps/size-steps.md` section 2). The bounds
  sum to zenoh-pico's image by construction; an image whose every job is at or under its bound is at
  or under zenoh-pico's.
- **Each job is read twice**: in the whole image (what the landing is judged by) and in the step
  (peer less client on each side), which is the part that grows with the number of faces.
- **A step counts only when it deletes an old path whole** and names what replaces it. A diet of a
  body that stays is not a step here.
- The doors are counted by area here. `docs/c-abi-migration/doors-l4.md` section 11 showed the api
  image's doors 41,352 B over by area and 7,877 B over by work, the rest being zenoh-pico's door
  work done in its language and session areas; the peer image's doors want the same count (section
  5.6).

## 3. The jobs

Whole image and step, by job, the largest excess first. "Owner" is the lane whose design holds the
structure that takes the job to its bound; section 5 says what that structure deletes in this
image.

| job | wz | zenoh-pico | over | step wz | step zenoh-pico | owner |
|---|---:|---:|---:|---:|---:|---|
| doors | 33,942 | 19,616 | +14,326 | +3,245 | +582 | edge-doors (`left-doors-small`) |
| rest | 13,285 | 784 | +12,501 | +7,050 | +12 | none (`S4-rest` reads it) |
| read-turn | 15,614 | 3,343 | +12,271 | +7,802 | +1,109 | l3-readturn-1215 |
| declare | 16,224 | 4,763 | +11,461 | +432 | 0 | l3-sessions-1215 |
| publish-tx | 14,580 | 4,296 | +10,284 | +2,943 | 0 | perf-tx-struct-1215 |
| open-close | 10,272 | 3,173 | +7,099 | +2,547 | +314 | session-open-1215 |
| peers | 12,994 | 6,153 | +6,841 | +6,904 | +1,555 | l3-readturn-1215 |
| transport | 10,021 | 6,598 | +3,423 | +1,019 | +394 | none (`left-read` reads it) |
| inbound | 5,126 | 2,542 | +2,584 | +204 | 0 | perf-rx-struct-1215 |
| links | 8,698 | 6,273 | +2,425 | +912 | 0 | perf-rx-struct-1215, link-widths-1215 |
| codec | 37,248 | 35,547 | +1,701 | +4,113 | +107 | sz-codec-1215 |
| heap | 3,117 | 1,521 | +1,596 | +185 | 0 | ww-heap (`left-heap`) |
| lease | 2,480 | 1,352 | +1,128 | +488 | +426 | l3-readturn-1215, drv-wait-1216 |
| text | 4,592 | 3,788 | +804 | +865 | 0 | ws-text-scout (`left-text`); link-words (WP-6) |
| residue | 690 | 0 | +690 | +129 | 0 | none |
| interfaces | 947 | 388 | +559 | +947 | 0 | none (`left-scouting`) |
| multicast | 318 | 220 | +98 | +283 | 0 | l3-group-1215 |
| matching | 2,942 | 2,848 | +94 | -35 | 0 | perf-tx-struct-1215 |
| scouting | 2,626 | 2,601 | +25 | +2,626 | +2,497 | none |
| advanced, liveliness, query, tasks, payload, platform, interest-replay | 7,428 | 14,189 | -6,761 | +1,329 | 0 | (under) |
| keyexpr | 7,937 | 13,423 | -5,486 | +47 | 0 | (under) |
| language | 20,219 | 46,653 | -26,434 | +4,850 | +1,646 | (under; falls with the bodies it is inlined in) |

The jobs over their bound hold 89,910 B above it. With each at its bound the image is 141,390 B
against zenoh-pico's 180,071 (0.785): that is the target, every job at or under zenoh-pico's.

Two readings the register's families give wrongly, said here so no step is designed on them:

- `wz_capi_coop::scout_port` (`open`, `Scouting::step`, `Scouting::begin`: 2,371 B in the api
  image) is the stepped scout `z_scout` and the open's lookup use: scouting work. The family
  `scouting` names `scout::` and not `scout_port::`, so the register files it under `rest`.
  Counted with it, scouting is over its bound in the peer image by about the port's bytes, not by
  +25 (the api image moves 3,286 B from `rest` and 46 from `open-close`). The family names `scout_port::` from this lane's
  next commit on; the rows follow at the register's next refresh.
- The step's `codec` (+4,113 against +107) is the accepting handshake's readers and writers
  (`InitSyn` and `OpenSyn` read, `InitAck` and `OpenAck` written). zenoh-pico's client build
  compiles its acceptor (`_z_unicast_handshake_listen`), so its step counts none of them; in the
  whole image the codec job is 1,701 over, the codec lane's.

## 4. zenoh-pico's peer step, and why wz's can be smaller by construction

zenoh-pico's `Z_FEATURE_UNICAST_PEER` adds, to a client that reads one peer:

- **a second read path**: the client's `_zp_unicast_read` reads its one peer
  (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `if (_z_unicast_client_read(ztu, curr_peer, &to_read)) {`),
  the peer build reads each of its peers by `_z_unicast_peer_read` with a stream state of its own
  and a buffer taken from the heap when a frame is split
  (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `peer->flow_buff = _z_zbuf_make(peer->flow_curr_size);`);
- **a wait rebuilt on every pass**: the read task walks the list into an `fd_set`, selects, and
  walks the list again to mark the ready peers
  (`vendor/zenoh-pico/src/system/unix/network.c` @ `int result = select(max_fd + 1, &read_fds, NULL, NULL, &timeout);`);
- **a list**: each accepted or dialled link is a heap node pushed on the transport's peer list
  (`vendor/zenoh-pico/src/transport/peer.c` @ `z_result_t _z_transport_peer_unicast_add(_z_transport_unicast_t *ztu, _z_transport_unicast_establish_param_t *param,`),
  walked and filtered by the lease task;
- **the accept**: a future on the executor its client already runs
  (`vendor/zenoh-pico/src/transport/unicast/accept.c` @ `_z_fut_fn_result_t _zp_unicast_accept_task_fn(void *ctx, _z_executor_t *executor) {`).

That is 8,642 B with the scout the peer build turns on (scouting +2,497, language +1,646 for the
list and the buffers, peers +1,555, read-turn +1,109, doors +582, lease +426, transport +394,
open-close +314, codec +107).

**The structure.** wz's client is the table of one row (`docs/size/steps/peer-rows.md` P13, and the
one face table of `docs/design/l3-one-session-body.md` section 3 on its lane): one read function
over the rows, one wait over a set that stands, one open, one close, the row's state as data. Then
the `peer` step adds only what a peer does that a client does not:

1. a row of kind listener, whose readable event is an accept into a new row in its handshake;
2. the responder arm of the one link machine (`sources/session/session_fsm_unicast.scxml` holds
   `Opening` and `Accepting` already), with its codecs;
3. the listen endpoints opened as rows by the one open.

Each is smaller than zenoh-pico's same work by construction, not by care:

- **No second read path.** The walk over rows is the client's body with a bound of 1, so the step
  pays no read body of its own; zenoh-pico's step pays its peer read beside its client read.
- **No list.** A row lies where the session's region (or its on-use column) puts it; adding a face
  writes a row and its mark, with no node, no push, no filter and no free. zenoh-pico's step pays the
  list's code in its language area.
- **No wait rebuilt.** The set stands for the session's life and is written by a row's step when
  what the row waits for changes (section 6); the wait reads it with nothing held. zenoh-pico's step
  pays two walks a pass.
- **No buffer taken on the read.** A row's stream remainder lies in the row's receive buffer; no
  allocation is on the read path in any build.

Expected step after the structures of section 5 (estimate): accept 500 to 800, the responder's
codecs 3,000 to 4,100 (counted in zenoh-pico's client), listen endpoints 300 to 600, scouting at
zenoh-pico's 2,500, the interface walk 300 to 400: 6,600 to 8,400 against 8,642. The client image
must not grow for it: a body made general for many rows folds for a bound of 1 (the R2 rule of
`docs/size/steps/peer-rows.md`), and every step is judged on the four images.

## 5. The structures, job by job

Each subsection names what goes, what one thing replaces it, why that is smaller than zenoh-pico's
same job, and which way it moves the cost of a message. The step ids are the register's
(`deploy/size_register.toml`); the lanes' own designs hold the code-level plans.

### 5.1 One read over the face table (read-turn, peers, lease, the read's share of rest)

Owner: l3-readturn-1215 (`docs/design/l3-one-session-body.md` sections 3, 4, 8.4 and 9;
`docs/design/f8-one-read-turn.md`). Step **WP-1** registers its reach in this image.

- **Goes**: the peer-only read bodies `session_turn`, the second face table (`PumpRows`,
  `LentOnceRows`, `FaceSlots`, their holds `hold_face`, `any_awake`, `set_rests`), the
  gathered wait (`link_wait`, `poll_on`'s array made each pass, `end_wait`), the look's second
  bodies (`step_look`, `begin_look`, `carry_look`), the face table's reconcilers (`walk`,
  `dial_besides`, `push_face`, `faces_full`, `remove_face`, `drain_closes`, `end_links`),
  the dues' three walks (`walk_dues`, `left_dues`, `PeriodicJobs::next_due_ms`).
- **Replaces them**: `read_once` over `FaceTable<Row>`: wait on the standing set, turn the ready and
  the due rows by their kind's step, the dues the table's least.
- **Why smaller than zenoh-pico's**: section 4: the walk is the client's body, the step pays the
  listener's kind and nothing else of the read. zenoh-pico's read-turn, peers and lease jobs in this
  image are 10,848 B; the bodies that stay are the one read (client 7,812 B of read-turn today,
  aimed at zenoh-pico's 3,343 by the lane) and the listener's step (about 600 B against
  `_zp_unicast_accept_task_fn`'s 552).
- **Message cost**: fewer instructions a pass (no gathering under the session's lock, no outbox
  carried after it); the same per message.

### 5.2 The listen endpoints opened as rows (open-close, peers)

Owner: session-open-1215 (`docs/design/open-close-one-body.md`), with the row's add from 5.1.
Step **WP-2**.

- **Goes**: `open_ports`, `port_refused` (two copies, the engine's and `LinkSupervisor`'s),
  `TransportState::listen_row`, `open_besides`, and the open's second walk over ports beside the
  dial.
- **Replaces them**: `open_row(endpoint, role)` of the one open, a listen endpoint being a row of
  kind listener and a refusal the open's one refusal.
- **Why smaller**: zenoh-pico opens its listen socket in `_z_new_transport_unicast` beside the dial,
  314 B in the step; wz's open writes a row for any endpoint, so a listen endpoint adds its kind's
  constructor only.
- **Message cost**: none; the open only.

### 5.3 What a face's peer declared, held by the session's relations (declare, rest)

Owner: pp-wait (2026-12-16). Design: `docs/size/steps/peer-rows.md` section 7.6, its R3b. Step
**WP-3**.

- **Goes**: the per-face sets of tables lent at each face's attach (the registry's sets, the spare
  sets built when a place is first taken, the per-set lends of `PeerTables`, `ReplyStage`,
  `FinalStage`), the per-face table builders and give-backs.
- **Replaces them**: one relation a kind a peer declares, its rows keyed by (face, id), a face's rows
  chained as the relation's index, a face's end deleting its rows by its column.
- **Why smaller**: it is zenoh-pico's form (`vendor/zenoh-pico/include/zenoh-pico/session/session.h`
  @ `_z_transport_peer_common_t *_peer;`), with wz's bounds in place of a list per kind: one lend at
  the open, no per-face composition. In the api image's owner view today the composition reads
  `engine::registry` 3,578, `face_table` 3,754, `row_pool` 3,325 against the client's 994, 619
  and 93; the peer image's figures are read with this note's next reading.
- **Message cost**: none; a received sample matches the session's own subscribers.

### 5.4 The put of many faces is the put of one (publish-tx)

Owner: perf-tx-struct-1215 (L3-3 of `docs/design/l3-sessions-1215.md`, `docs/design/one-message-paths.md`).
Step **WP-4**.

- **Goes**: the put's second forms over faces: `put_on_links` beside `put_on_dial` and
  `put_on_faces`, the per-face pass and the walk that picks the next one (`next_peer` where the
  engine reaches it, `pin_walk`), the wait for every face's room (`wait_links_room`,
  `send_by_passes`, `end_hold`, `let_go_links`).
- **Replaces them**: the put's plan judged once in L3 (the faces its key reaches, a set of rows), one
  leg a row written through the transport's one send place in this preset (`face-send-places` off).
- **Why smaller**: zenoh-pico's peer step adds nothing to its put (0 B): its put walks its peer list
  in its client body. With the put's walk over a table of rows, wz's step adds nothing either.
- **Message cost**: one walk of the plan's rows a put; no second pass for a held face.

### 5.5 What a new face is told (declare, interest-replay)

Owner: l3-sessions-1215 (L3-2 of `docs/design/l3-sessions-1215.md`, held as a debt behind L3-1).
Step **WP-5**.

- **Goes**: `replay::at_once`'s own walk (`tell_rows`, `send`, `declared`, `retracted`) for a face
  that comes up.
- **Replaces it**: the one writer of what a face is owed (`write_owed`), a new face being a face
  owed everything.
- **Why smaller**: zenoh-pico pushes every declaration to a new peer by the same body as an
  interest's answer (`_z_interest_push_declarations_to_peer`); one writer is that form.

### 5.6 The doors of the peer image counted by the work (doors)

Owner: edge-doors (`left-doors-small`, `docs/c-abi-migration/doors-l4.md` section 11). The step for the
peer is +3,245 against +582: the listen endpoints in the config, the peers' info doors. The
14,326 B by area are first counted by the work, as doors-l4 section 11 counted the api image's
(zenoh-pico's doors call its collections, counted in its language area: 46,653 B against wz's
20,219 in this image); the rules R1 to R5 of that section then apply to what is left. No step of
this note is registered for it: `left-doors-small` is the row.

### 5.7 An endpoint read once into its row (text)

Owner: link-words, which does the same work on its lane. Step **WP-6**.

- **Goes**: the endpoint's text read again where each reader needs it: `address_text::read_socket_addr`
  and `read_ip_addr` at each dial and listen, `EndpointView::link_config` per link, the dialled
  text kept beside the address (`dialled_text`, `LinkTexts::copied`).
- **Replaces them**: one parse of an endpoint at the open into the row's socket address and its
  link settings; the text written back from the address only where a door asks for it.
- **Why smaller**: zenoh-pico parses a locator once into `_z_endpoint_t` and keeps it; wz's step
  reads the text per use (+865 against 0).
- **Message cost**: none.

### 5.8 What has no structure yet

- **transport** (+3,423, step +1,019): the handshake's actions binding (`SessionActionsBinding`, the
  machine's effects, `begin_handshake`, `send_open_lent`) against zenoh-pico's straight-line
  handshake. The larger structure is the host context lent to a turn
  (`docs/size/steps/peer-rows.md` section 5.5, SCE request S1): the binding holds no handle and the
  effects write the row directly. It needs an SCE change and a pin move; no lane holds it.
- **rest** (+12,501, step +7,050): after section 3's scouting correction, the peer's part is the
  read's and the put's bodies of 5.1 and 5.4; the client's part is `S4-rest`'s reading.
- **heap** (+1,596): ww-heap (`left-heap`). **text** beyond WP-6: ws-text-scout (`left-text`).
- **residue** (+690), **interfaces** (+559): the `left-*` readings; the interface walk is the
  listener's expansion of an unspecified address, zenoh-pico's 388 B.

## 6. The wait of many faces: performance

zenoh-pico, per pass of its read task: a walk of the peer list into an `fd_set`, one `select`, a
second walk to mark the ready peers, one receive per ready peer; per lease period a walk and filter
of the list; on a split stream frame, a heap buffer (section 4). Cost a pass: O(N) in the peers,
one wait call, an `fd_set` of 128 B on the stack, `FD_SETSIZE` bounding the descriptors.

wz today: each pass gathers the wait under the session's lock (`link_wait`, `poll_on` filling an
array of `pollfd`), keeps a set of what it found, and carries the duties it decided after the lock.

The structure, three parts:

1. **The standing set** (l3-readturn-1215, `docs/design/l3-one-session-body.md` section 9, with
   `peer-proportion`'s F5 folded into it): an entry a row, written by the row's own step when what
   it waits for changes; the wait reads it with nothing held.
2. **The joined wake written once a wait** (pp-wait-1216's branch): a sender rings the session's
   wake only where its mark was clear.
3. **The set kept by the host where the host keeps one** (step **WP-7**, owner pp-wait, as the
   host's realisation of the readturn lane's section 9 contract, which bounds it): on Linux the
   standing set is an `epoll` set registered at the row's edges, so a pass is one `epoll_wait` and
   a receive per ready row, O(ready) instructions, no array rebuilt and no descriptor bound; on a
   stack with only `select` (lwIP) the set is the stack's `select` over the rows' entries in row
   order, as today. The host's form is the runtime's (`wz-runtime-posix`), chosen by the build's
   host, not by a switch.

Against zenoh-pico per pass: one wait call either way, O(ready) against O(N) walks, no `fd_set`
on the stack, no allocation on the read; per message unchanged.

## 7. Does the sum cover the excess

| job | over | owner | the owner's target | covered |
|---|---:|---|---|---|
| read-turn, peers, lease | 20,240 | l3-readturn-1215 | each family at zenoh-pico's (`l3-one-session-body.md` 4) | by bound |
| doors | 14,326 | edge-doors | the work paired first (`left-doors-small`) | by bound, once paired |
| declare | 11,461 | l3-sessions-1215 | peer sessions -5,000 or more at L3-1, the family at zenoh-pico's after L3-2 | by bound |
| publish-tx, matching | 10,378 | perf-tx-struct-1215 | L3-3, set on L3-2's tip | by bound |
| open-close | 7,099 | session-open-1215 | the family at zenoh-pico's | by bound |
| inbound, links | 5,009 | perf-rx-struct-1215, link-widths-1215 | L3-4; the link's buffers | by bound |
| codec | 1,701 | sz-codec-1215 | `codec-parity.md` | by bound |
| heap | 1,596 | ww-heap | `left-heap` | by bound |
| text | 804 | link-words, ws-text-scout | WP-6, `left-text` | by bound |
| multicast | 98 | l3-group-1215 | the family at zenoh-pico's | by bound |
| **owned** | **72,712** | | | |
| rest | 12,501 | none (a reading, `S4-rest`) | | in part: 5.1 and 5.4 take the peer's share, section 3's correction moves the scout's port to scouting |
| transport | 3,423 | none (a reading, `left-read`) | | no |
| residue, interfaces, scouting | 1,274 | none | | no |
| **left with no owner** | **17,198** | | | |

What is left with no owner is 17,198 B, of which `rest` is 12,501. The structures that cover it,
the largest first:

1. **The rest read by work**: the scout's port to scouting (3,332 B in the api image), where
   scouting's bound is zenoh-pico's, the peer's read and put bodies to 5.1 and 5.4; what is left
   after both is `S4-rest`'s reading, and wants a structure once it is read by body.
2. **The handshake's binding as the row's** (5.8): the larger structure for transport, an SCE
   request (host context lent to a turn) and a pin move.
3. **The doors counted by the work** (edge-doors): the api and client images' doors were already
   under zenoh-pico's by the work; the peer's are paired the same way before any step is designed
   on the area's figure.

## 8. Steps registered, and steps with no owner

| step | structure | owner | families | estimate, B | deletes |
|---|---|---|---|---:|---|
| WP-1 | 5.1 | l3-readturn-1215 | read-turn, peers, lease, rest | 9,000 to 15,000 | `Session::session_turn`, `PumpRows::hold_face`, `PumpRows::any_awake`, `Session::walk_dues`, `AddedFaces::dial_besides`, `DirectFace::step_look`, `DirectFace::begin_look` |
| WP-2 | 5.2 | session-open-1215 | open-close, peers | 1,500 to 2,500 | `LinkPlan::open_ports`, `LinkPlan::port_refused`, `TransportState::listen_row`, `Session::open_besides` |
| WP-3 | 5.3 | pp-wait | declare, rest | 1,500 to 4,000 | |
| WP-4 | 5.4 | perf-tx-struct-1215 | publish-tx, rest | 1,500 to 2,900 | `Session::put_on_links`, `Session::wait_links_room`, `Session::send_by_passes` |
| WP-5 | 5.5 | l3-sessions-1215 | declare, interest-replay | 400 to 900 | `at_once::tell_rows` |
| WP-6 | 5.7 | link-words | text | 400 to 900 | `address_text::read_socket_addr`, `Session::dialled_text` |
| WP-7 | 6 | pp-wait | read-turn | 0 to 500 | `net::poll_on`, after WP-1 |

Owners given by the coordinator on 2026-12-16: WP-3 and WP-7 to pp-wait, WP-6 to link-words,
`left-doors-small` to edge-doors, `left-heap` to ww-heap, `left-text` to ws-text-scout. What has
no owner is section 5.8's: the handshake's binding (transport) and the client's share of `rest`.

Each step is accepted as `docs/design/l3-sessions-1215.md` section 4 accepts its: on its tip
against its merge base, the four images (nostd, pdef, api, ship) each at or below the base, and the
family's explain as stated; a step whose reading does not fall is not landed. The estimates order
the steps; the bound judges them.
