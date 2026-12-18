# WP-1: the peer's faces in one table, its dials made where its first face comes up

Status: design, lane l3-readturn, step **WP-1** of `docs/size/win-design/win-peer.md` section 5.1
(`deploy/size-steps/register/WP-1.toml`), a structural replacement on `pico-peer-coop`. The owner's
rule of 2026-12-18 holds it: no step lands before its completion table reads every image at or under
its base, the deleted bodies in linked bytes and the new shape measured by a spike. This note is
that table's first half; the second (the spike's reading) is asked of the main session (section 6).

Figures: **L** read off the size ledger's explain reports, **R** reasoned from the source, **M** a
measurement asked for. The **L** reports are those of the measurement tree of 2026-12-18:
`pico-peer-coop` at `45543c07c9`, `pico-api-coop-nostd` and `pico-client-coop-nostd` at
`bfcc727abc`, zenoh-pico pin `6a881c21dad1`. A body's bytes are its symbol's, summed over the
areas its lines lie in.

## 1. What section 5.1 named, and whose each body is now

Section 5.1 lists every body of the peer's read. Since it was written, the read's work was given
out by the register in rows of its own; this step counts none of theirs.

| body | peer | api | client | whose |
|---|---:|---:|---:|---|
| `Session::walk` | no symbol | no symbol | no symbol | stays: inlined into `Session::row_turn` (1,070 / 1,306 / 857) in every image, it is the face row's one step (`docs/design/l3-one-session-body.md` section 10). Its write mark and its tell are changed by S3-6-4 part 2 (`docs/size/steps/s3-6-put-lane.md` 8.2.1); agreed with that lane on 2026-12-18 that neither changes its signature or its answer |
| `DirectFace::step_look`, `begin_look` | no symbol | no symbol | no symbol | gone with the look's fold (l3-one-session-body.md section 10, step 1) |
| `Session::session_turn`, `walk_dues` | 786, 456 | 2,362, 466 | - | RD-1 |
| `Session::seat_wait`, `IdleWait::wait` | 1,999, 422 | 3,789, 422 | 976, 581 | l3-W2 (`docs/size/steps/pass-wait.md`) |
| `net::poll_on` | 446 | | | WP-7 |
| `Session::look`, `SessionState::look`, `DirectFace::lookup_turn` | 2,419, 2,282, 1,313 | | | l3-W1 |
| `Session::accept_links`, `TransportState::listen_row`, the ports | 2,038, 1,641 | 2,419 | - | PF-4 |
| `LinkSupervisor::drain_closes`, `tell_end` | 803, 574 | 748, - | -, 317 | close-P1: they run once, at the session's close, not in the read |
| `LinkSupervisor::link_to_node` | 350 | 350 | - | the node rule (`docs/size/steps/peer-as-pico.md` PF-7), no row yet |

What is left to this step is the second table of faces, the three bodies that make and let go of a
face's records, and the dials of the endpoints besides the dial role's:

| group | body | peer | api | client |
|---|---|---:|---:|---:|
| A, the second table | `PumpRows::hold_face` | 215 | 233 | - |
| | `PumpRows::set_rests` | 54 | 62 | - |
| | `PumpRows::any_awake` | - | 139 | - |
| | `LentOnceRows::row` | 35 | 35 | - |
| | the lines of `once_rows` and `pump_rows` inlined into their callers (by owner, peer) | 1,168 | **M** | - |
| B, a face made and let go of | `FaceLinks::take_row` | 328 | 365 | - |
| | `AddedFaces::push_face` | 217 | 248 | - |
| | `FaceLinks::remove_face` | 177 | 315 | - |
| C, the dials besides | `Session::dial_besides` (`AddedFaces::dial_face` inlined) | 1,313 | 1,663 | - |

The client links none of them (a table of one inline row and no listen), nor does `nostd`.

## 2. zenoh-pico's bodies for the same work

Each body's bytes **L**; its lines' bytes **M** (the explain reports keep no line table of
zenoh-pico; asked with this note).

| work | zenoh-pico body @ needle | bytes | what its lines do **R** |
|---|---|---:|---|
| a peer kept | `_z_transport_peer_unicast_add` (`vendor/zenoh-pico/src/transport/peer.c` @ `ztu->_peers = _z_transport_peer_unicast_slist_push_empty(ztu->_peers);`) | 322 | the peers' lock taken, a node pushed on the list, the peer's fields written one by one, the lock let go |
| | `_z_transport_peer_unicast_clear`, `_common_clear`, `_unicast_copy`, `_common_copy`, `_elem_clear`, `_eq`, `_size` | 354 | the list's element functions |
| the peers dialled | `_z_add_peers` (`vendor/zenoh-pico/src/transport/manager.c` @ `z_result_t _z_add_peers(_z_transport_t *zt, const _z_id_t *session_id, _z_pending_peers_t *pending_peers,`) | 380 | one pass at the open, then a retry with backoff or a hand-over to the task |
| | `_z_add_peers_impl` (@ `static z_result_t _z_add_peers_impl(_z_transport_t *zt, const _z_id_t *session_id, _z_pending_peers_t *pending_peers,`) | 286 | each pending locator dialled (`_z_new_peer`), marked done or failed |
| | `_zp_add_peers_task_fn` (@ `_z_fut_fn_result_t _zp_add_peers_task_fn(void *ztu_arg, _z_executor_t *executor) {`) | 453 | the retry as a task of the executor, bounded by the open's timeout |
| | `_z_pending_peers_copy_from_locators`, `_move`, `_clear`, `_has_pending`, `_null`, `_elem_clear` | 708 | the pending list |
| **sum** | | **2,503** | |

zenoh-pico keeps its peers in a list of nodes and walks it to wait, to lease and to send; wz keeps
them in a table whose rows lie where the session's region puts them, and keeps a second table of
the same places for the read.

## 3. The structure

**One table** (`docs/design/l3-one-session-body.md` section 3). A place of the session core's
`FaceTable` lays its two parts at one address computed from its number: the part the session's
lock guards (`FacePlace`, as today) and the part the read and the sends reach without it
(`DirectFace`, today a row of `PumpRows`). The table keeps one kinds column and one bound of held
places, written under the session's lock and read by a walk with none, as the pump's are today; the
second copy of each goes (the session core's kinds and the pump's kind mark become one), and with them
`hold_face`, `set_rests` as a table method (the rest mark is the read half's and stays there) and
`any_awake` as a walk of its own. The two stores of the second table (lent from the arena,
`LentOnceRows`; made on use, `OnceRows`) become the two forms of the one table's store, whose
place maker writes both parts.

What it keeps, as the put lane's step S3-6-4 relies on it (`Session::step_face_windows`, told
2026-12-18): the rows stay walkable with no lock in the order of the places (`walked_at`'s
contract), and a new link's bound, kind and place parts are written before its bring-up's fence, as
`take_row` and the placing write them today. Where the merge moves the store of the bound or the
name of the walk, that lane is told in one line before the commit.

**One make, one let-go.** `FaceLinks::take_row` makes both parts of the place and marks it held;
`remove_face` lets both go and marks it free. `AddedFaces::push_face` and the pump's
`hold_face` calls beside them go: they write the second table's copy of what the take wrote.

**The dials made where the dial role's first face comes up.** Today the dial role's look notes
`Besides::Due` when its life reaches `Up` or `Held`; the session's due reads it, the session's
turn finds `SeatCalls::besides` and calls `dial_besides`, which takes the lock again and dials
each endpoint row but the settled one. In the structure the edge that moves the dial role's life
to `Up` or `Held` dials them, under the hold it already has, through the one `dial_face`
(zenoh-pico's `_z_add_peers_impl` loop); the retry of one refused stays its own life's
(`LinkRole::Added`), as zenoh-pico's task retries a pending peer. Gone: `dial_besides`, the
`Besides::Due` read of the session's due and `SeatCalls::besides`. That edge is the look's today
and l3-W1's event after it (`docs/design/read-life-by-events.md`); the step is written at whichever
stands when it lands.

**R**, to settle in the spike: `dial_besides` is called today with no face's read slot held,
because a dial makes another place's row (`row_for`, `make_face_row`) and, where places may be
held by a send (`wz_place_waits`), may find that row's place held (`RowFor::Held`). At the dial
role's edge its own slot is held and no other; a dialled row is a free place, which no read holds.

## 4. The completion table

| group | deleted, peer / api | the new shape, peer / api | target, peer / api |
|---|---:|---:|---|
| A | 304 named and the inlined lines of the second table (1,168 by owner in peer, of which the walks that stay are **M**) / 469 and **M** | the walks over the one table's kinds column, no new body | -300 to -700 / -400 to -800 |
| B | 722 / 928 | one make and one let-go of both parts, about 250 and 150 **R** | -300 to -400 / -500 to -600 |
| C | 1,313 / 1,663 | the dial loop at the edge with `dial_face` (about 1,100 of `dial_besides` in peer is `dial_face`, which stays) **R** | -150 to -400 / -200 to -500 |
| **sum** | | | **-750 to -1,500 / -1,100 to -1,900** |

By image: `nostd` and the client 0 (none of the bodies linked); `pdef` and `ship` in the api's
form, **M**; `pico-peer-coop` and `api` as above. RAM **R**: one of the two bounds and one of the
two kind marks a place go; no word is added.

The register's estimate for WP-1 (5,200 to 11,200) counted the bodies section 1 gives to other
rows; this step's own reach is the table's sum.

## 5. The steps

- **WP-1a, the dials at the dial role's edge** (group C). Deletes `Session::dial_besides`,
  `SeatCalls::besides`, the `Besides::Due` arm of the session's due. Tests: the three of
  `faces_added` kept (the open short until each endpoint came up once; the dial role dials only its
  settled endpoint once the besides were dialled), and one that a session whose dial role came up
  dials each endpoint besides in that same read, with no turn of the session's own entry
  (`takes.session_turns` unmoved). Red if the dial is left to the session's turn.
- **WP-1b, one table** (groups A and B, one step: the bound and the take move together). Deletes
  `PumpRows::hold_face`, `set_rests`, `any_awake`, `PumpRows`' bound, `AddedFaces::push_face`,
  the second store's maker calls. Tests: `pump_rows`' tests of the bound moved to the one table
  (a face placed past the bound is walked, a face let go of at the end draws the bound back, the
  dial role's place held for the table's life), and the listen and group suites unchanged.

WP-1a first: it is local to the dial role's edge. WP-1b touches the rows' store, which the row
lane's WW-ROW steps (lane link-slots) write the link into; it starts after the spike, on the tip
they stand at then.

## 6. The spike asked for

One branch, monomorphic, on the peer case: WP-1a and WP-1b written as the structure says, no
dynamic dispatch, no closure and no helper split off for the spike's sake. Measured by the size
verdict on the four images and `pico-peer-coop` against its merge base, with an explain of
`pico-peer-coop` and `pico-api-coop-nostd` on the names of section 1's second table and the
lines of `zenoh-pico`'s section 2 bodies. The steps start when that reading puts each image at or
under its base.
