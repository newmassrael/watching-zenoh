# CONN: the faces' rows read by one body

Status: design, 2026-12-18, lane rx-deliver-1218 (replacement RXD, its CONN part). Read from the
explain report of main `40e52bfc6e` for `pico-api-coop-nostd` (measured commit `e54abad383`,
zenoh-pico pin `6a881c21dad1`), the same report `docs/size/steps/sessions-map.md` reads. The
experiment of section 5 is committed and not measured by this lane: its figures are the
coordinating session's. Every figure not read off the report is an estimate and says so.

The job is CONN of the sessions map: what a program is told of the session's faces (a listener of
transports or links, its history) and what it asks of them (`z_info_transports`, `z_info_links`).
Only the api image builds it (`connectivity`): the client and peer images link no body of it.

## 1. zenoh-pico: the same job

Read as whole bodies, because zenoh-pico does the job in the doors area and its containers in the
language area: 124 bodies, 12,580 B (doors 7,965, language 2,928, sessions 996, transport 595,
codec 96), the admin space's encoders left out. Its reads of the peers, by the source function of
each line:

| function (file @ function) | B | bodies | what it reads |
|---|---:|---|---|
| `src/api/api.c` @ `z_info_links` | 754 | 1 | every peer, its link made and handed, under one hold of the peer mutex |
| `src/api/connectivity.c` @ `_z_connectivity_replay_link_history` | 363 | 1 (in `z_declare_link_events_listener`) | the link history: every peer under one hold |
| `src/api/connectivity.c` @ `_z_connectivity_replay_transport_history` | 359 | 1 (in `z_declare_transport_events_listener`) | the transport history, the same |
| `src/api/api.c` @ `z_info_transports` | 274 | 1 | every peer's transport |
| `src/api/connectivity.c` @ `_z_connectivity_link_fill` | 402 | 3 | a link made of a peer |
| `src/api/connectivity.c` @ `_z_connectivity_dispatch_link_put_for_peer` | 178 | 1 | a peer's link handed to a listener |

Four walks of the peers, each written where it is used: 1,750 B. A history walks once under one
hold and calls the listener inside it
(`vendor/zenoh-pico/src/api/connectivity.c` @ `static void _z_connectivity_replay_link_history(`);
the listing does the same
(`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_info_links(const z_loaned_session_t *zs, z_moved_closure_link_t *callback,`).
An event is told off one clone of the listener map
(`vendor/zenoh-pico/src/api/connectivity.c` @ `snapshot = _z_connectivity_link_listener_intmap_clone(&session->_connectivity_link_event_listeners);`).

## 2. wz: every body of the job

64 bodies, 14,522 B (sessions 7,883, doors 4,688, transport 1,025, driver 549, language 255,
unclassified 60, codec 54, heap 8); over zenoh-pico by 1,942 B. The change's producers write the
face plane inside the bodies of the read and of the groups (`look` 424 B, `tell_member` 172,
`group_life` 59, `let_go_state` 51, `meet_join_seated` 10 by line), where zenoh-pico's
`_z_connectivity_peer_connected` and `_z_connectivity_peer_disconnected` are whole bodies of the
job: counted with them wz is over by about 2,650 B. The sessions map's 7,866 B (one area) and
6,900 B (two areas, by file) counted zenoh-pico's containers and doors short; this section's
reading replaces them.

| body | B | of it in the reader of the rows (section 3) |
|---|---:|---:|
| `Session::tell_faces` | 3,013 | 1,238 |
| `connectivity::declare_listener` | 3,011 | 1,236 |
| `<SessionState as Telling>::read_row` | 2,018 | 1,827 |
| `z_info_links` | 935 | 293 (`face_link_at`) |
| `connectivity::link_of_row`, its closure | 1,170 | - |
| `ListenerGate::tell`, `retire` | 1,041 | - |
| `z_info_transports` | 479 | 135 (`face_link_at`) |
| `StatePlaces::faces` | 392 | - |
| `connectivity::declare_link_listener_row`, `declare_transport_listener_row` | 583 | - |
| `connectivity::event_of_row` | 350 | - |
| `connectivity::value_clone`, `value_drop`, `value_take`, `value_check`, `value_null` | 536 | - |
| `FacePlane::close`, `Order::hold`, `release_listener` | 357 | - |
| the 43 doors of the transports, links and their events (`z_link_*`, `z_transport_*`, `z_declare_*_events_listener` ...) | 637 | - |
| total | 14,522 | 4,729 |

## 3. The structural cause

The faces' rows are read by one function written once,
`crates/wz-capi-coop/src/engine/told.rs` @ `fn read_row`, asked for one of three rows
(`AskedRow`): the next change untold (the hand-out of the changes, `tell_faces`), a row as the
changes announced it (a listener's history, `declare_listener`), a row as it stands (`z_info_*`,
the admin space, a link's facts). The compiler made a body of it for each ask: two inlined in their
only callers and one out of line, each pruned to its ask. The line table says so: the copy in
`tell_faces` holds the seat's decode and the untold change's take (`of_seat` 33 B, `take_first`
205) and no walk; the one in `declare_listener` holds the walk (`Pick::offer` 64) and the
announced read (`Untold::announced` 89); the body out of line holds the walk (`Pick::offer` 120)
and the standing member's read (`group::member` 218, `from_wire` 176, `member_zid` 101).
Each copy carries the row's read and its texts' copy out (`told.rs` @ `read_row`: 839, 760 and 743
B by line). The one walk is written once and compiled three times: 4,301 B.

The doors that list the faces each inlined `Session::face_link_at` and its copy of the row out
(`z_info_links` 293 B, `z_info_transports` 135).

Not a cause: the history reads a row a hold (`announced_face_link_at` takes the session's lock for
each row and walks from the first), which costs time, n holds and n walks for n rows, and no byte:
its body is the inlined copy above. zenoh-pico calls the listener inside the walk under the peer
mutex; wz calls it with no lock held so a callback may call the session, so a row is copied out
before each call.

## 4. Target structure and what it deletes

One reader of the faces' rows, one body: `read_row` out of line with the ask read at run time, so
the change's hand-out, the history and every read of the standing rows call one body; and one
`face_link_at` out of line, which the doors that list the faces call. It is the shape the
engine's hand-out already has (`crates/wz-capi-coop/src/engine/pinned.rs` @ `fn call_pinned`,
one out-of-line body every producer calls).

| what goes | B (by line, report of section 2) |
|---|---:|
| the copy of `read_row` in `Session::tell_faces` | 1,238 |
| the copy of `read_row` in `connectivity::declare_listener` | 1,236 |
| the copy of `face_link_at` in `z_info_links` | 293 |
| the copy of `face_link_at` in `z_info_transports` | 135 |
| total | 2,902 |

What grows (estimate): the body of `read_row` takes the untold and the announced reads beside the
standing one, about 650 to 850 B over its 1,827 (`take_first`, `of_seat`, `announced` and their
arms of `read_row`); `face_link_at` becomes a body of about 250 to 300 B; each caller keeps a call
and its row's copy, about 40 B each. Target: the api image about 1,000 to 1,500 B smaller
(estimate). The reader then is about 2,900 B against zenoh-pico's four walks, 1,750: what is left is
the group member's read off the group's peer table, which WW-ROW (`docs/size/steps/ww-u-row.md`)
reads as one row with the face's.

No body is deleted whole: the copies are deleted, and the bodies that held them stay with their own
work.

## 5. Completion proof

Experiment `7618019c48` on `rx-deliver-1218` (parent `8203e02153`, origin/main merged): the
structure of section 4 whole, as two lines, `#[inline(never)]` on `read_row` and on
`Session::face_link_at` (the build of `connectivity`). Asked of the coordinating session: the
size verdict of `nostd` and `api` against the parent. Expected: `api` falls by the estimate of
section 4, `nostd` 0 (it builds no `connectivity`). Its figures go to the step's row
(`measured`) when they come; a growth of either image withdraws the step.

## 6. Steps

| step | what | after | estimate |
|---|---|---|---:|
| RXD-C1 | the faces' rows read by one body (section 4), the experiment of section 5 | - | 1,000 to 1,500 |

RXD-C1 is CONN's one step: after it CONN is over by about 400 to 900 B by whole bodies (estimate),
the member's read (WW-ROW's) and the doors' shapes. The history's hold per row is a time residue,
not a size step; it is not registered.

The other two jobs of this lane, REMOTE and DELIVER, have notes of their own, each before its first
step. `OL-2b` (one dispatcher and one hand-out of what a peer declared) and `OL-2d` (the engine's
row view out) name no body and are this lane's from today: each is replaced by the rows of its
note, or withdrawn by it.
