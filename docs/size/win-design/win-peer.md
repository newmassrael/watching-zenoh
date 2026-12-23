# The peer image against zenoh-pico's: every job at its bound, the peer step the accept alone (win-peer)

Status: design, 2026-12-16, lane win-peer. Nothing was built, run or measured by this lane. Every
byte figure is a reading named beside it (the explain of main `2046ddc676` unless another is named)
or an estimate marked so. It applies
`docs/size/steps/size-steps.md` section 2 (each job bounded at zenoh-pico's same job) to the peer
image `pico-peer-coop` and takes `docs/size/steps/peer-proportion.md` and
`docs/size/steps/peer-rows.md` up to today's main; it changes neither. It writes no code: its
steps are owned by the lanes named in their rows, or listed in section 8 as having none.

## 1. The reading

The explain of `pico-peer-coop`, `pico-client-coop-nostd` and their siblings on main `2046ddc676`
(`scripts/lib/size_ledger_gate.py --explain`, zenoh-pico `6a881c21dad1` as the same build), by
area. It already counts the engine's driver and transport modules in the area of their layer
(`0a76673413`); the register's rows of `59a1f16e3d` (the image 231,300 B, sessions +43,617,
transport +12,174, driver +9,735) were read before that move and are not used below.

| area | wz | zenoh-pico | over | step wz | step zenoh-pico |
|---|---:|---:|---:|---:|---:|
| sessions | 61,314 | 29,888 | +31,426 | +11,830 | +2,884 |
| doors | 33,954 | 19,616 | +14,338 | +3,245 | +582 |
| transport | 38,729 | 16,863 | +21,866 | +14,702 | +2,912 |
| driver | 29,470 | 16,560 | +12,910 | +9,802 | +511 |
| codec | 37,248 | 35,547 | +1,701 | +4,113 | +107 |
| heap | 3,117 | 1,521 | +1,596 | +180 | 0 |
| keyexpr | 7,937 | 13,423 | -5,486 | +47 | 0 |
| language | 20,218 | 46,653 | -26,435 | +4,846 | +1,646 |
| (unclassified) | 8 | 0 | +8 | +8 | 0 |
| **image** | **231,995** | **180,071** | **+51,924** | **+48,773** | **+8,642** |

The step is what the `peer` build adds over the client's (`pico-client-coop-nostd`, read in the
same run), on each side:

| | wz | zenoh-pico | over |
|---|---:|---:|---:|
| `pico-client-coop-nostd` | 183,222 | 171,429 | +11,793 |
| the `peer` step (peer less client) | 48,773 | 8,642 | +40,131 |
| `pico-peer-coop` | 231,995 | 180,071 | +51,924 |

So 77 percent of the peer image's excess is the step: the body that a build of many faces adds
over a build of one. The client's own excess is the other lanes' (section 3); the step is what this
note is about.

## 2. Method

- **A job is a job of the ledger** (`jobs` of `deploy/size_ledger.json`: a unit of work both
  libraries do, each byte placed on each side by its owner module and the name of its body), as
  the explain reads it for this case. Its bound is zenoh-pico's same job
  (`docs/size/steps/size-steps.md` section 2). The bounds sum to zenoh-pico's image by
  construction; an image whose every job is at or under its bound is at or under zenoh-pico's.
- **The register's families split the large jobs finer** (`[[family]]` of
  `deploy/size_register.toml`: bodies named by pattern on both sides, summed over the areas
  sessions, driver and transport, so the area boundary of section 1 does not move them). The steps
  of section 8 name families, since a family names the bodies a step deletes.
- **Each job is read twice**: in the whole image (what the landing is judged by) and in the step
  (peer less client on each side), which is the part that grows with the number of faces.
- **A step counts only when it deletes an old path whole** and names what replaces it. A diet of a
  body that stays is not a step here.
- **The doors are counted by the work.** By area the peer image's doors are 14,338 B over; the
  ledger's `doors` job, which places zenoh-pico's door work done in its language and session
  files with the doors (as `docs/c-abi-migration/doors-l4.md` section 11 did for the api image),
  reads 7,626 B over (section 5.6).

## 3. The jobs

### 3.1 By the ledger's jobs

The explain of section 1 by job (`size-ledger: pico-peer-coop: function bytes by job` and the same
line of the client), the largest excess first. "Owner" is the lane whose design holds the structure
that takes the job to its bound; section 5 says what that structure deletes in this image.

| job | wz | zenoh-pico | over | step wz | step zenoh-pico | owner |
|---|---:|---:|---:|---:|---:|---|
| session | 66,115 | 25,936 | +40,179 | +13,056 | +216 | l3-session-owners, l3-readturn-1215, perf-tx-struct-1215, session-open-1215, pp-wait (by family, 3.2) |
| unicast | 24,843 | 13,697 | +11,146 | +9,527 | +1,615 | perf-rx-struct-1215, l3-readturn-1215; the handshake's binding none (5.10) |
| links | 16,598 | 6,559 | +10,039 | +3,388 | 0 | link-widths-1215, perf-rx-struct-1215; the listeners' ports session-open-1215 (WP-2) |
| doors | 28,136 | 20,510 | +7,626 | +1,219 | +381 | edge-doors |
| scouting | 7,264 | 3,197 | +4,067 | +7,259 | +2,869 | win-peer (WP-8, WP-9), ws-text-scout-1216 (WS-2, WS-3); a remainder (5.9) |
| tasks | 7,808 | 5,926 | +1,882 | +1,454 | +1,822 | l3-readturn-1215, drv-wait-1216 |
| multicast | 1,313 | 85 | +1,228 | +765 | 0 | l3-group-1215 |
| heap | 2,745 | 1,521 | +1,224 | +217 | 0 | ww-heap (`left-heap`) |
| codec | 36,843 | 35,703 | +1,140 | +3,572 | +134 | sz-codec-1215 |
| machines | 1,007 | 0 | +1,007 | +401 | 0 | the handshake lane, a6b35d29acb618a08 (5.10) |
| text | 10,224 | 9,384 | +840 | +2,708 | +4 | link-words (WP-6), ws-text-scout (`left-text`) |
| system | 3,696 | 3,070 | +626 | +658 | +121 | none: the peer case's form (5.10) |
| other | 8 | 0 | +8 | +8 | 0 | none |
| advanced | 63 | 2,369 | -2,306 | 0 | 0 | (under) |
| connectivity | 0 | 205 | -205 | 0 | 0 | (under) |
| keyexpr | 8,082 | 13,423 | -5,341 | +47 | 0 | (under) |
| collections | 17,250 | 38,486 | -21,236 | +4,494 | +1,480 | (under; falls with the bodies it is inlined in) |
| **image** | **231,995** | **180,071** | **+51,924** | **+48,773** | **+8,642** | |

The jobs over their bound hold 81,012 B above it. With each at its bound the image is 150,983 B
against zenoh-pico's 180,071 (0.838): that is the target, every job at or under zenoh-pico's. The
step, paired job by job, is over by 40,131 B: session +12,840, unicast +7,912, scouting +4,390,
codec +3,438, links +3,388, collections +3,014, text +2,704, doors +838, multicast +765, system
+537, machines +401, heap +217, and the small rest; tasks is under (-368).

### 3.2 By the register's families

The finer split the steps name, from the register's rows of `59a1f16e3d` summed over the three
areas (so the boundary move does not touch them; the whole image then read 231,300 B). The
register's next refresh, on the reading of section 1, replaces these rows.

| family | wz | zenoh-pico | over | step wz | step zenoh-pico | owner |
|---|---:|---:|---:|---:|---:|---|
| doors | 33,942 | 19,616 | +14,326 | +3,245 | +582 | edge-doors (`left-doors-small`) |
| rest | 13,285 | 784 | +12,501 | +7,050 | +12 | none (`S4-rest` reads it) |
| read-turn | 15,614 | 3,343 | +12,271 | +7,802 | +1,109 | l3-readturn-1215 |
| declare | 16,224 | 4,763 | +11,461 | +432 | 0 | l3-session-owners |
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
| scouting | 2,626 | 2,601 | +25 | +2,626 | +2,497 | win-peer (WP-8), ws-text-scout-1216 |
| advanced, liveliness, query, tasks, payload, platform, interest-replay | 7,428 | 14,189 | -6,761 | +1,329 | 0 | (under) |
| keyexpr | 7,937 | 13,423 | -5,486 | +47 | 0 | (under) |
| language | 20,219 | 46,653 | -26,434 | +4,850 | +1,646 | (under; falls with the bodies it is inlined in) |

The families over their bound hold 89,910 B above it (the families cancel less within a job than the
jobs do, hence more than 3.1's 81,012).

### 3.3 The step by module

The step of the three areas sessions, driver and transport (+36,334 B against +6,307) by the
modules that grew, grouped by the structure that takes them, read from each area's list of its 30
largest modules (a module under that cut on one side reads as absent, so the groups hold 32,921 of
the 36,334):

| group | wz modules | step wz | zenoh-pico's same work in its step |
|---|---|---:|---|
| read and faces | `wz_runtime_coop::faces` +4,428, `engine::direct` +3,254, `faces_added` +1,265, `once_rows` +946, `faces::wait` +640, `face_table` +598, `registry` +379, `drive` +347, and smaller | +12,360 | `read.c` +1,089, `lease.c` +226, `executor.h` +494, `transport.h` +177 |
| scouting and interfaces | `scout_port` 1,306, `interfaces` 1,201, `hello_table` 948, `look_up` 820, `scout` 758, posix `multicast` 461 and `scouting` 410, `scouting_host` 459 | +6,363 | `scout.c` 2,361, and `api.c`'s `z_scout` |
| links and listen | `ip_stack` +1,251, posix `stream` +758, `link::records` +690, `faces::ports` 399, posix `net` +359, and smaller | +3,987 | `manager.c` +1,081, `session.c` +322 |
| handshake, both arms | `session_actions` +1,922, `link_life` +952, `transport::state` +212, the machines +384 | +3,470 | `accept.c` 339 (its codecs in its client) |
| the session engine, mixed | `engine` +1,992, `open::region` +317, `arena` +269, `runtime_cell` +228, `replay` +159, `due_word` +101 | +3,066 | `api.c` +582 |
| put | `push::put` +703, `send_place` +563, `transport_tx` +232 | +1,498 | 0 |
| text | `address_text` 967, `locator_text` +277, `locator_grammar` +95, `endpoint` +36 | +1,375 | `endpoint.h` +4 |
| system | `wz_host_sync` and its unix half, `wz_cdylib_runtime` | +802 | |

zenoh-pico's list and buffers of section 4 land in its language area (`string.h` +359,
`iobuf.h` +135, `intmap.h` +126) and in its `collections` job (+1,480).

### 3.4 `rest` by the work

The family `rest` (+12,501 in 3.2, step +7,050 against +12) is what no family's pattern names. Read
by the modules of 3.3 and the patterns of the register (an estimate: the log names a generic body
only by its type, not its method, so the split by body waits for the refresh):

| part | step wz, estimate | goes to |
|---|---:|---|
| the stepped scout's port (`Scouting::step`, `Scouting::begin`, `scout_port::open`, `drain`) | 2,000 to 2,400 | the family `scouting` (`edb5c40270`); section 5.8 |
| the open's look and the direct face's second bodies (`DirectFace::step_look`, `begin_look`), the once rows | 2,000 to 3,000 | WP-1 |
| the put's waits over faces (`wait_links_room`, `send_by_passes`) | 300 to 600 | WP-4 |
| the engine's other `Session` methods the patterns do not name | 1,500 to 2,500 | read by body at the refresh |
| the client's share (whole 6,235 against 772) | | `S4-rest`'s reading |

The two readings the families gave wrongly, said here so no step is designed on them:

- `wz_capi_coop::scout_port` (`open`, `Scouting::step`, `Scouting::begin`) is the stepped scout
  `z_scout` and the open's lookup use: scouting work. The family `scouting` named `scout::` and
  not `scout_port::`, so the register filed it under `rest`; the ledger's `scouting` job (owner
  `scout|hello`) already counts it, which is why that job reads 7,264 B and the family 2,626. The
  family names `scout_port::` from `edb5c40270` on; the rows follow at the register's next refresh.
- The step's `codec` (+4,113 by area, +3,572 by job, against about +120) is the accepting
  handshake's readers and writers (`InitSyn` and `OpenSyn` read, `InitAck` and `OpenAck`
  written). zenoh-pico's client build compiles its acceptor (`_z_unicast_handshake_listen`), so
  its step counts none of them; in the whole image the codec job is 1,140 over, the codec lane's.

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

That is 8,642 B with the scout the peer build turns on; by the ledger's jobs scouting +2,869,
tasks +1,822, unicast +1,615, collections +1,480 (the list and the buffers), doors +381, session
+216, codec +134, system +121, text +4; by file `scout.c` 2,361, `read.c` +1,089, `manager.c`
+1,081, `api.c` +582, `executor.h` +494, `accept.c` 339, `session.c` +322, `lease.c` +226.

**The structure.** wz's client is the table of one row (`docs/size/steps/peer-rows.md` P13, and the
one face table of `docs/design/one-session-body.md` section 3 on its lane): one read function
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
codecs 3,000 to 3,600 (counted in zenoh-pico's client), listen endpoints 300 to 600, scouting at
zenoh-pico's 2,869, the interface walk 300 to 400: 7,000 to 8,300 against 8,642. The client image
must not grow for it: a body made general for many rows folds for a bound of 1 (the R2 rule of
`docs/size/steps/peer-rows.md`), and every step is judged on the four images.

## 5. The structures, job by job

Each subsection names what goes, what one thing replaces it, why that is smaller than zenoh-pico's
same job, and which way it moves the cost of a message. The step ids are the register's
(`deploy/size_register.toml`); the lanes' own designs hold the code-level plans.

### 5.1 One read over the face table (read-turn, peers, lease, the read's share of rest)

Owner: l3-readturn-1215 (`docs/design/one-session-body.md` sections 3, 4, 8.4 and 9;
`docs/design/face-read-turn-and-link-life.md`). Step **WP-1** registers its reach in this image.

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

### 5.2 The listen endpoints opened as rows (open-close, peers, links)

Owner: session-open-1215 (`docs/design/open-close-one-body.md`), with the row's add from 5.1.
Step **WP-2**.

- **Goes**: `open_ports`, `port_refused` (two copies, the engine's and `LinkSupervisor`'s),
  `TransportState::listen_row`, `open_besides`, and the open's second walk over ports beside the
  dial; the listeners' own table beside the face table (`wz_runtime_coop::faces::ports`, `Ports`
  and its `settle`, 399 B, only in the peer).
- **Replaces them**: `open_row(endpoint, role)` of the one open, a listen endpoint being a row of
  kind listener in the face table and a refusal the open's one refusal.
- **Why smaller**: zenoh-pico opens its listen socket beside the dial (`manager.c` +1,081 and
  `session.c` +322 in its step, with its peer add); wz's open writes a row for any endpoint, so a
  listen endpoint adds its kind's constructor only, and a listener needs no table of its own.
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

Owner: perf-tx-struct-1215 (L3-3 of `docs/design/l3-session-owners.md`, `docs/design/one-message-paths.md`).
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

Owner: l3-session-owners (L3-2 of `docs/design/l3-session-owners.md`, held as a debt behind L3-1).
Step **WP-5**.

- **Goes**: `replay::at_once`'s own walk (`tell_rows`, `send`, `declared`, `retracted`) for a face
  that comes up.
- **Replaces it**: the one writer of what a face is owed (`write_owed`), a new face being a face
  owed everything.
- **Why smaller**: zenoh-pico pushes every declaration to a new peer by the same body as an
  interest's answer (`_z_interest_push_declarations_to_peer`); one writer is that form.

### 5.6 The doors of the peer image counted by the work (doors)

Owner: edge-doors (`left-doors-small`, `docs/c-abi-migration/doors-l4.md` section 11). By area the
doors are 14,338 B over and the step +3,245 against +582; by the work (the ledger's `doors` job,
which places zenoh-pico's door work done in its language and session files with its doors) they
are 7,626 B over and the step +1,219 against +381: the listen endpoints in the config, the peers'
info doors. By the job's families: pubsub +2,706, keyexpr +2,372, declare +1,828, session +926,
other +469, ownership +318; payload (-312) and query-get (-681) are under. The rules R1 to R5 of
doors-l4 section 11 apply to these families. No step of this note is registered for it:
`left-doors-small` is the row.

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

### 5.8 The open's look as the dial of the face table's first row (scouting)

Owner: win-peer (2026-12-16). Step **WP-8**, after WP-1. The ws-text-scout lane's WS-2 (one
locator reader) and WS-3 (the scout's table of calls gone) share the job; the order with WS-3 is
agreed with that lane: WS-3 follows WP-8.

The body reading of the job. It is +4,067 in the image and its step +7,259 against +2,869; it is
the whole of the step's scouting, since the client scouts nothing (5 B). Its bodies in this
reading, each over all areas: the `z_scout` door and its keep of a Hello (`wz_capi_pico::scout`,
1,894), the scout's open of a socket per interface (`scout_port::open`, about 1,830, with the
interface walk `wz_runtime_posix::interfaces` 1,201 against zenoh-pico's 388), the Hello table
(948) and the Hello read (783), the window's step and begin (`Scouting::step` 860,
`Scouting::begin` 297), the group's ask socket (`ScoutMembers::open_asker`, about 880), the
multicast locator's parse (677). zenoh-pico's is `_z_scout_inner` 1,992 with
`_z_scout_process_hello` 255 and its doors' 836.

The open's look is not a second scout: `Lookup::begin` and `Lookup::step` step the one
`Scouting` (`crates/wz-capi-coop/src/look_up.rs`), as zenoh-pico's open calls its scout
(`vendor/zenoh-pico/src/net/session.c` @
`_z_hello_slist_t *hellos = _z_scout_inner(what, *zid, &mcast_locator, timeout, true);`), and a
socket per interface is zenoh-pico's form too (`deploy/wz-config.toml`, the scouting group
switch). What the look adds is how it is held: beside the face table, in a part of the arena of
its own, its sockets behind a table of calls because the engine does not name their type.

- **Goes**: the engine's own holding of the look: the field `lookup` of the engine, the arena's
  part for it (`lay_lookup`, the parts `Lookup` and `LookupRecord`, `lookup_place`,
  `cell_holding`), the look's place holder that lends its bytes from a link's transmit slot
  (`PlaceHolder::over`, `LookPlace::placed`), and the open's wiring of it (`held.lookup()`, the
  give-up on a close).
- **Replaces them**: the look is what it already is in the walk, the dial of the dial role's first
  row (`DialFrom::LookedUp`), held where that row's dialled link will lie: while it looks, the
  row's link place holds a `Scouting` over the link layer's own datagram socket type (`L` is
  `IpLinks<U, ...>`, and `U` is the socket `ScoutMembers` opens), the row's step (WP-1) steps
  it, and its sockets are the row's entries in the standing wait set (section 6). A found node
  writes the row's dials, and the link takes the place the look leaves.
- **Why smaller**: zenoh-pico's open calls its scout on its own socket type with no place and no
  table of calls; with the look a row typed by `L`, wz's holds no part, no holder and no erased
  sockets of its own, and the engine names the sockets' type, which is what WS-3 needs to delete
  `LookupPort`, `PortPlace` and the forwards (its estimate, 150 to 300, is that erasure alone).
- **Estimate**: 300 to 700 B of its own (`look_up`'s holder and rows 229 in this reading, the
  arena's part and the open's wiring); the look's step bodies on the direct face
  (`DirectFace::begin_look`, `step_look`, 591 of `look_up`'s bytes) are WP-1's deletes.
- **Message cost**: none per message. The look's sockets wake the read when a Hello arrives,
  where today the read steps the look at the dial's held deadline (`hold_dial_until`), so a
  found node is dialled at its answer.

What is left of the job after WS-2 (the locator's parse, 677), WS-3 (150 to 300) and WP-8 (300 to
700) is about 2,400 to 2,900 B, in bodies, not in a path doubled: the open of the members and the
group's asker, the interface walk against zenoh-pico's 388, the Hello table and read against
`_z_scout_process_hello`'s 255, and the door's keep of a Hello. Section 5.9 takes the Hello's part.

### 5.9 A Hello decoded once into its row, the door handed the row (scouting)

Owner: win-peer (2026-12-16). Step **WP-9**, after WP-8; its bodies are read again on WP-8's tip.

A Hello today is read three times and built twice. The window's take decodes it whole to stage it
(`Marks::stage_at` through `advertised_locators` and `read_hello`: the role, the zid, the count
of locators), keeps its bytes where they were read, and writes its marks again when the machine
takes it (`commit`); each reader then decodes the bytes again (`TableHello::read_each`, out of
line, for a delivery and for the look's rows); a delivery builds a lent hello on its frame, a table
of views and a `HelloState` per Hello (`lend_hello`); and a hello the program keeps walks those
views twice more (`keep`, `locator_bytes`).

- **Goes**: the second decode (`TableHello::read_each`, `TableHello::read`), the staged length
  and its second write of the marks (`Marks::stage_at`'s stage, `HelloTable`'s copying `stage`,
  `commit`'s rewrite), the delivery's lent hello built on the frame (`lend_hello`), and the kept
  copy's walks of views (`locator_bytes`, `keep`'s count pass).
- **Replaces them**: one decode a datagram, at the window's take, which writes the Hello's row in
  the table beside its bytes: its version, role, zid and each locator's span (its offset and
  length in the bytes it arrived in), as many as `SCOUT_HELLO_LOCATORS`. A delivery, the look's
  rows (WP-8) and the door read the row; the door's loaned hello is the row, its locators the row's
  spans lent as views; a kept hello copies the row and its spans' bytes in one pass.
- **Why smaller**: it is zenoh-pico's form. zenoh-pico decodes a Hello once and builds its row once
  (`vendor/zenoh-pico/src/session/scout.c` @
  `z_result_t _z_scout_process_hello(const _z_s_msg_hello_t *message, _z_hello_slist_t **hellos, bool exit_on_first) {`,
  255 B), the version, role, zid and locators of `_z_hello_t`, and hands that row to the
  callback; it copies each locator into a string of its heap, where wz's row holds spans of the
  bytes already kept, so by construction the row costs no copy and no allocation. Neither form
  drops a second Hello of one zid, and this step does not add that rule.
- **Estimate**: 500 to 1,000 B (`TableHello::read_each` 184 in this reading, the staging and
  `commit`'s rewrite about 250, `lend_hello`'s share of `z_scout` about 200, the kept copy's
  second walk about 200, less the row's writer).
- **Message cost** (a scout's, open-time): one decode a Hello where there are two and one more a
  delivery; no table of views on a delivery's frame (`SCOUT_HELLO_LOCATORS` views of 16 B each).

What is left of the job after WS-2, WS-3, WP-8 and WP-9 is about 1,400 to 2,400 B: the open of a
socket a member and the group's asker (`scout_port::open` about 1,830, `open_asker` about 880)
and the interface walk (1,201 against 388), which WS-3's reading of the api image found stay under
any shape. It is read against `_z_scout_inner`'s open of its links on WP-9's tip; no structure
is registered for it.

### 5.10 What has no structure yet

- **transport** (+3,423, step +1,019): the handshake's actions binding (`SessionActionsBinding`, the
  machine's effects, `begin_handshake`, `send_open_lent`) against zenoh-pico's straight-line
  handshake. The larger structure is the host context lent to a turn
  (`docs/size/steps/peer-rows.md` section 5.5, SCE request S1): the binding holds no handle and the
  effects write the row directly. It needs an SCE change and a pin move; no lane holds it.
- **rest** (+12,501, step +7,050): section 3.4 splits it; after the scouting correction and the
  read's and the put's bodies of 5.1 and 5.4, the step's part left is about 1,500 to 2,500 B of the
  engine's `Session` methods, read by body at the refresh; the client's part is `S4-rest`'s.
- **machines** (+1,007, step +401): the SCE runtime and the generated link machine, the responder
  arm with it. The ledger bounds it at 0, since zenoh-pico's handshake is straight-line code in its
  unicast job; the machine's bytes are judged with the handshake's, under the binding's structure
  above. Owner: the handshake lane, a6b35d29acb618a08 (the coordinator, 2026-12-16), the same seam as
  the host context lent to a turn.
- **system** (+626, step +537), judged against zenoh-pico's system job. zenoh-pico's is the same in
  both builds (`src/system/unix/system.c` 1,876 and `network.c` 444 in each; step +121). wz's
  step is the lock: the client reads `wz_host_sync::raw` 672 B, the peer `wz_host_sync` 762
  (with `RawLock::lock_contended`, 194), `raw` 472 and a larger unix half (418 against 284), the
  futex wait of a lock another thread can hold. That is the case's form, not the peer's work: the
  client's case builds `os-host,link-udp,link-tcp,single-thread`, the peer's
  `os-host,link-udp,link-tcp,peer,scout` (`scripts/lib/capability_cost_gate.py`), so without
  `single-thread` its host lock is the host's lock and not the flag (`wz-host-sync`'s
  `one-thread`), while the case requires a single-threaded image as the client's does. The
  verdict: no structure; the peer case states `single-thread` as the client's does, which this
  lane's commit after this note's makes (`scripts/lib/capability_cost_gate.py`, the case
  `pico-peer-coop`), the readings it moves taken at its landing. With it the job is expected at
  about 3,000 against 3,070 (estimate: the lock's 762 + 472 - 672 and the unix half's 134 go), at
  its bound; by the work it is still over, since zenoh-pico's job counts its socket calls
  (`network.c` 444), which wz counts in `links`, and `runtime_cell` grows with the faces
  (1,157 against 929).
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

1. **The standing set** (l3-readturn-1215, `docs/design/one-session-body.md` section 9, with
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

By the ledger's jobs (3.1), the bound being zenoh-pico's same job:

| job | over | owner | the owner's target | covered |
|---|---:|---|---|---|
| session | 40,179 | l3-session-owners, l3-readturn-1215, perf-tx-struct-1215, session-open-1215, pp-wait | by family (3.2): declare, read-turn, peers, lease, publish-tx, matching, open-close, each at zenoh-pico's | by bound, but for its share of `rest` (3.4) |
| unicast | 11,146 | perf-rx-struct-1215, l3-readturn-1215 | L3-4 (inbound), the one read | in part: the handshake's binding (family `transport`, +3,423) has none (5.10) |
| links | 10,039 | link-widths-1215, perf-rx-struct-1215, session-open-1215 | the link's buffers; L3-4; WP-2's ports | by bound |
| doors | 7,626 | edge-doors | the doors families (5.6) | by bound |
| tasks | 1,882 | l3-readturn-1215, drv-wait-1216 | the one read's task | by bound |
| multicast | 1,228 | l3-group-1215 | the job at zenoh-pico's; the scout's group socket in it (461 of the step) is scouting's work | by bound |
| heap | 1,224 | ww-heap | `left-heap` | by bound |
| codec | 1,140 | sz-codec-1215 | `codec-parity.md` | by bound |
| text | 840 | link-words, ws-text-scout | WP-6, `left-text` | by bound |
| scouting | 4,067 | win-peer, ws-text-scout-1216 | WP-8, WP-9, WS-2, WS-3 | in part: 1,600 to 2,700; the members' open and the interface walk (1,400 to 2,400) have no step (5.9) |
| machines | 1,007 | the handshake lane, a6b35d29acb618a08 | the host context lent to a turn | by bound, with the binding (5.10) |
| system | 626 | win-peer | the peer case stating `single-thread` | at its bound once stated (5.10) |
| **owned** | **81,004** | | | |
| other | 8 | none | | no |
| **left with no owner** | **8** | | | |

By the families (3.2) the same split reads 72,712 owned and 17,198 with no owner, of which `rest`
is 12,501; 3.4 gives most of rest's step to the families its bodies do the work of (scouting, WP-1,
WP-4). What is left with no owner, the largest first, and the structure that would cover it:

1. **The scouting job's members and interfaces** (1,400 to 2,400 after WS-2, WS-3, WP-8 and WP-9,
   5.9): read against `_z_scout_inner`'s open of its links on WP-9's tip.
2. **The handshake's binding as the row's** (5.10; the family `transport` 3,423 inside unicast,
   with the job `machines` 1,007 that the handshake lane holds): an SCE request (host context lent
   to a turn) and a pin move.
3. **The rest read by body** (3.4): the step's 1,500 to 2,500 B of engine methods no family names,
   and the client's share (`S4-rest`).
4. **system** (626): no structure; the peer case states `single-thread` as the client's does
   (5.10).

## 8. Steps registered, and steps with no owner

| step | structure | owner | families | estimate, B | deletes |
|---|---|---|---|---:|---|
| WP-1 | 5.1 | l3-readturn-1215 | read-turn, peers, lease, rest | 9,000 to 15,000 | `Session::session_turn`, `PumpRows::hold_face`, `PumpRows::any_awake`, `Session::walk_dues`, `AddedFaces::dial_besides`, `DirectFace::step_look`, `DirectFace::begin_look` |
| WP-2 | 5.2 | session-open-1215 | open-close, peers, links | 1,900 to 3,500 | `LinkPlan::open_ports`, `LinkPlan::port_refused`, `TransportState::listen_row`, `Session::open_besides`, `Ports::settle` |
| WP-3 | 5.3 | pp-wait | declare, rest | 1,500 to 4,000 | |
| WP-4 | 5.4 | perf-tx-struct-1215 | publish-tx, rest | 1,500 to 2,900 | `Session::put_on_links`, `Session::wait_links_room`, `Session::send_by_passes` |
| WP-5 | 5.5 | rx-deliver-1218 (withdrawn 2026-12-18, `docs/size/steps/replay-one-walk.md`) | declare, interest-replay | - | `at_once::tell_rows` |
| WP-6 | 5.7 | link-words | text | 400 to 900 | `address_text::read_socket_addr`, `Session::dialled_text` |
| WP-7 | 6 | pp-wait | read-turn | 0 to 500 | `net::poll_on`, after WP-1 |
| WP-8 | 5.8 | win-peer | scouting, rest | 300 to 700 | `lookup_place`, `cell_holding`, `PlaceHolder::over`, `LookPlace::placed`, `ArenaPlan::lay_lookup`, after WP-1 |
| WP-9 | 5.9 | win-peer | scouting | 500 to 1,000 | `TableHello::read_each`, `TableHello::read`, `Marks::stage_at`, `lend_hello`, `locator_bytes`, after WP-8 |

Owners given by the coordinator on 2026-12-16: WP-3 and WP-7 to pp-wait, WP-6 to link-words,
`left-doors-small` to edge-doors, `left-heap` to ww-heap, `left-text` to ws-text-scout. WP-8 and
WP-9 to win-peer, the scouting job being this lane's, and the machines job to the handshake lane
(the coordinator, 2026-12-16); WS-3 follows WP-8 (agreed with ws-text-scout-1216). What has no
owner is the scouting job's members and interfaces (5.9) and section 5.10's: the handshake's
binding (transport) and the client's share of `rest`; the system job is the peer case's form,
stated by this lane (5.10).

Each step is accepted as `docs/design/l3-session-owners.md` section 4 accepts its: on its tip
against its merge base, the four images (nostd, pdef, api, ship) each at or below the base, and the
family's explain as stated; a step whose reading does not fall is not landed. The estimates order
the steps; the bound judges them.
