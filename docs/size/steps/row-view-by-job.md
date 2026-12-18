# OL-2d: the engine's row view, read by job

Status: read, 2026-12-18, lane rx-deliver-1218 (lane RXD, its CONN part). Read from the line table
of main `40e52bfc6e` for `pico-api-coop-nostd`, `pico-client-coop-nostd` and `pico-peer-coop`
(the same explain reports `docs/size/steps/sessions-map.md` reads; zenoh-pico pin `6a881c21dad1`).
Every figure is a byte of a source line inside a body of the image (by line); a figure not read off
the table is an estimate and says so. Of the files read here only
`crates/wz-capi-coop/src/engine/told.rs` changed on main since (RXD-C1, `7618019c48`): its
figures are as of `40e52bfc`. Nothing here was built or measured.

`OL-2d` (`docs/size/win-design/sessions-one-layer.md` section 4) is to take out "the engine's own
view of the rows": `registry`, `reach`, `hold`, `column`, `ledger`, `filter_scope`, read there as
a second index of rows the core already holds, 5,000 to 7,000 B for CONN and DECL together. The
deliver note gave DELIVER's part of it (`pinned`, `deliveries`) 0
(`docs/size/steps/deliver-one-hand-out.md` section 4). This note reads what is left, and what of it
is CONN's: what a program is told of the session's faces and what it asks of them
(`docs/size/steps/conn-one-reader.md`).

## 1. zenoh-pico: the same work

Each module, the work zenoh-pico does for it, by line over the api image:

| wz module | the work | zenoh-pico | B |
|---|---|---|---:|
| `registry` | each face's row: what its peer declared, the face's tokens and departures, the dispatch of a face's records | `src/transport/peer.c` (a peer's entry, `_z_transport_peer_unicast_add` 856) and `src/session/interest.c` (what a peer declared, `_z_interest_process_declares` 525, `_z_interest_process_undeclares` 414) | 1,804 + 4,897 |
| `filter_scope` | which faces a write is sent to under a filter | `src/net/filtering.c`, `include/zenoh-pico/net/filtering.h` (`_z_write_filter_create` 856, `_z_write_filter_callback` 501) | 2,195 |
| `reach`, `hold` | the session held, and reached without holding it | the session's rc and weak rc, inlined at every door (`include/zenoh-pico/session/weak_session.h`, `include/zenoh-pico/collections/refcount.h`) | 6,334 |
| `ledger` | when the session's bookkeeping is owed | the lease and keep-alive tasks (`src/transport/*/lease.c`) | 2,042 |
| `column` | an advanced subscriber's ordering of its sources, one machine | the advanced subscriber's own state | - |

zenoh-pico keeps one index the wz session does not: a write filter holds a list of its own of the
peers' declarations that meet its key, kept by a callback of the Interest on every declare,
undeclare and lost connection
(`vendor/zenoh-pico/src/net/filtering.c` @ `static void _z_write_filter_callback(const _z_interest_msg_t *msg, _z_transport_peer_common_t *peer, void *arg) {`),
beside the declarations themselves. wz reads the face's rows the core holds
(`crates/wz-capi-coop/src/engine/registry.rs` @ `fn any_declares(&self, plane: Plane, keyexpr: &str, rule: KeyRule) -> bool {`):
one relation, the shape `OL-2d` was to reach.

## 2. wz: the modules' lines, by the body they are in

api image: 4,699 B of the six modules' lines, in 77 bodies; client 1,259 B, peer 1,673 B. **No
line of them is in a body of CONN** (the bodies of `docs/size/steps/conn-one-reader.md` section 2:
`tell_faces`, `connectivity::*`, `read_row`, `z_info_*`, `ListenerGate`, `StatePlaces::faces` ...),
in any of the three images. By the job of the body (api):

| job of the body | B (bodies) | largest |
|---|---:|---|
| FACES, the face table and its rows | 1,649 (24) | the `FaceSets` and `OtherSets` methods 932 (of their bodies' 1,175, section 3), `SetSource::build` 139, `ControlParts::lose_face` 131, `FaceLinks::take_row` 108 |
| REMOTE, a peer's declarations | 708 (3) | `DirectSink::declare` 597 (`split_with`, `dispatch_declare_record`, `admit_token`, `lend_token` inlined) |
| OPEN, CLOSE, GET: the engine reached and held | 656 (11) | `EngineRows::claim` 340, `Session::get_on` 67, `clear_row` 52 |
| REPLY, QUERY | 479 (11) | `Dispatch::pin_request` 189, `Session::hand_reply` 85, `QueryMarshal::reply` 52, `admit_to` 50 |
| FILTER, PUT | 335 (7) | `Session::put_on_faces` 81, `Reach::group` 58, `batch_door` 48, `faces_reached` 48 |
| LIVE | 216 (2) | `Session::hand_lost_tokens` 132, `Departed::take_lost_token` 84 |
| DELIVER | 202 (3) | `Session::pin_walk` 147 (`next_history_token`) |
| GROUP | 183 (2) | `LendTx` 176 (`member_ask`) |
| ADV | 145 (5) | `declare_subscriber_state` 48, `column_hold_of` 35 |
| DUES | 97 (5) | `Session::session_turn` 44 |
| READ and the rest | 29 (4) | |

The two other files named with `OL-2d` when this note was asked for are not its modules and are
not CONN's either: `crates/wz-session-core/src/send_place.rs` (5,011 B over the api image) is the
batch writer of every send (`PlaceState::push_within` 620, `chain_from` 484, its lines in the
groups' and the replies' senders), and `crates/wz-session-core/src/session_tables/told.rs` (1,380 B)
is the replay's and the groups' (`replay::at_once::tell_rows` 479, `GroupNotes` 290). CONN's one
file among those read, `crates/wz-capi-coop/src/engine/told.rs` (2,643 B), is the reader of the
faces' rows, whose copies RXD-C1 put in one body (api -288, landed).

## 3. The structural cause

None of the replacement kind. The six modules are not an index the core already holds:

- `registry` defines the element of the core's face table (`FacePlace<RowHold, Told, Rec>`, its row
  the core's `FaceRow`) and what the engine does with a face's records; nothing in it copies a
  row. `reach` and `hold` are the engine's own holders, where zenoh-pico holds its session by rc
  (6,334 B by line against the 788 of `reach` and `hold`). `column`, `ledger` and `filter_scope` are the work of ADV, DUES and
  FILTER.
- Their lines are each job's own, inlined in that job's bodies (77 in api): the 7,646 B of
  `sessions-one-layer.md` section 2 was a count by file of 24 jobs' lines, not a layer a step can
  take out whole. Taking a module out moves its lines into its callers.

The one view in them is a seam: the engine reads the core's face table through two traits called
through a vtable, `FaceSets` and `OtherSets`
(`crates/wz-capi-coop/src/engine/registry.rs` @ `pub(super) trait FaceSets {`), whose one
implementor in each image is the face table of the session's one `Rec`
(`impl<Rec: 'static> FaceSets for FaceTable<Rec> {`; `TestFaces` in the tests). Its methods are
bodies of their own: api 1,175 B (`any_declares` 187, `any` 164, `next_id` 154, `split_with` 149,
`retracting` 126, `each_retracting` 114, `each` 102, `held` 89, `set` 45, `set_mut` 45), client 480,
peer 661. Five of them are kept out of line on purpose (`held`, `each`, `any_declares`, `next_id`,
`retracting`: the comment above each says each caller inlined the walk) and stay bodies whatever
the call. What the vtable costs is what a direct call would not: two vtables, an indirect call at
each call site, and `set`, `set_mut`, `split_with`, `each_retracting` and `OtherSets::any` (517 B)
kept out of line where a direct call could inline them.

## 4. Target structure and what it deletes

No replacement: `OL-2d` deletes no body. Its six modules stay, each the work of its job, counted in
that job's row (`OL-2b` REMOTE, the GET and REPLY rows, `DT-5` FILTER ...). CONN's part of it is 0;
DELIVER's is 0 (the deliver note).

The seam is a diet: the engine's callers of the face table generic over a `FaceSets` type (one
instance in an image) in place of `&dyn FaceSets`, which `OL-1` named and folded into `OL-2d` and
`OL-3`. It deletes the vtables and lets the five methods named last in section 3 inline where that pays;
it deletes no walk.
Estimate 0 to 200 B on api, sign not known: `DT-1` measured a seam taken out growing the nostd
image by 480 B, its shared body inlined at every call (`sessions-map.md` section 4).

## 5. Completion proof

No step to prove: the reading of section 2 is the proof that `OL-2d` has no body to delete, and
the line table holds every byte named above. The single-form experiment of the seam, `RXD-F1`, is
registered and not built: it is of the size the coordinating session deferred `RXD-D1` at.

## 6. Steps

| step | what | kind | estimate |
|---|---|---|---|
| `OL-2d` | the engine's row view out | withdrawn by the coordinating session (no body to delete); the rows after it follow `OL-2a`, `OL-1`'s face sets go into `RXD-F1` | 0 |
| `RXD-F1` | the face table read with no vtable (section 4) | diet | 0 to 200 B, api |

CONN is left over zenoh-pico by about 1,650 B by whole bodies after RXD-C1, with no further cause
of this lane's kind (`docs/size/steps/conn-one-reader.md` section 6).
