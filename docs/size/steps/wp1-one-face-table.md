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

### 4.1 Read again as WP-1b starts

Two facts of the code move groups A and B (read at `0aa0e09197`, bytes of the explain at
`e05fe3eebb`, peer / api):

- The two kind copies differ on purpose. A place whose face left but is still owed its departure
  (`keep_departed`) keeps its kind in the session's table while the pump marks its row free
  (`take_out` lets the pump's mark go before `remove_face`), and a taken link's row is marked
  walked by `take_link`, after `push_face` placed it. One column therefore holds the place's kind
  and, beside it, whether the walk reaches it: the walk mark that `hold_face` writes stays, and
  what goes is its bound and the second column (section 8).
- The bytes by owner: `pump_rows` 253 / 528, `once_rows` 915 / 1,033, `face_table` 947 / 1,106;
  by body, `hold_face` 215 / 430 in pieces, `set_rests` 98 / 90, `any_awake` none / 262,
  `push_face` 318 / 334.

So A and B are two steps, b2 (section 7) before b1 (section 8): with the two parts of a place at
one address the table reads a place's kind from the row at its own place, while b1 taken first would
carry a column type tied to the rows' engine types through the registry's `FaceTable<Rec>` alias,
its `FaceSets` impl and its test tables.

## 5. The steps

- **WP-1a, the dials at the dial role's edge** (group C). Deletes `Session::dial_besides`,
  `SeatCalls::besides`, the `Besides::Due` arm of the session's due. Tests: the three of
  `faces_added` kept (the open short until each endpoint came up once; the dial role dials only its
  settled endpoint once the besides were dialled), and one that a session whose dial role came up
  dials each endpoint besides in that same read, with no turn of the session's own entry
  (`takes.session_turns` unmoved). Red if the dial is left to the session's turn.
- **WP-1b, one table**, in two steps: **b2**, the two parts of a place at one address (section 7),
  then **b1**, one kind column (section 8). Deletes, over both: `LentOnceRows` and `OnceRows` as the
  rows' store, the made byte, `with_dial_row`, `count_face_rows`, `make_face_row`,
  `ArenaPlan::lay_direct_faces`, the face table's `PlacedRows` kinds column, the pump's bound,
  `PumpRows::hold_group`'s bound, `AddedFaces::push_face`. Tests: `pump_rows`' tests of the bound
  moved to the one table (a face placed past the bound is walked, a face let go of at the end draws
  the bound back, the dial role's place held for the table's life), a row never made read as free
  by a walk, and the listen and group suites unchanged.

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

## 7. WP-1b, step b2: the two parts of a place at one address

The ultimate form of section 3's one table: a place of the face table is one block, the part the
session's lock guards (`FacePlace`) and the part the read reaches with none (`DirectFace`) at one
offset of it, so one store and one maker hold both, and one kind column (step b1, section 8) reads
the row at the place's own address.

### 7.1 What each policy lays out today, and in the step (**R**, read at `0aa0e09197`)

| policy (images) | today | the step |
|---|---|---|
| region with faces (`wz_face_spans`: `pico-peer-coop`, `pico-api-coop-nostd`) | two arena parts: `ArenaPart::FaceRows`, `face_sets` places of `Arena::span(face_row)` (`ArenaPlan::lay_face_rows`, the face table's `Strided` over them, `Sets::write_face_table`); and `ArenaPart::DirectFaces`, `face_sets` rows of `LentOnceRows::ROW_BYTES` (`ArenaPlan::lay_direct_faces`), a byte a row saying whether it is made, then the rows | one part, `face_sets` blocks of `Arena::span(row_at + size_of::<DirectFace>())`, `FacePlace` at offset 0 and the row at `row_at`, the next offset aligned for a row. The face table's `Strided` and the pump's view are over the same blocks at one stride. The made byte goes: the span is laid zero (`Laid::zeroed_span`), and a row's marks word read zero is a row that holds nothing (`RowKind::Free`, no bit set), so the walk passes over a row never made as it passes over one let go of; a row's making writes every part but its marks word, which only the session's lock's holder sets, by read-modify-write |
| on use (`wz_on_use`: `pico-default`, the DLL) | two columns of `MAX_FACE_SETS`: `Allocated`'s `Option<NonNull<FacePlace>>` (under the lock) and `OnceRows`' `AtomicPtr<DirectFace>` (read with none), and two allocations a place made at its first face (`Allocated::place`, `OnceRows::made` with its exchange) | one column of `AtomicPtr` a place, read with no lock, and one allocation of the block's layout, made at the place's first face under the session's lock, so its pointer is stored once with release and no exchange is asked; zenoh-pico keeps a peer the same way, one allocation a node of its peers' list (`vendor/zenoh-pico/src/transport/peer.c` @ `ztu->_peers = _z_transport_peer_unicast_slist_push_empty(ztu->_peers);`) |
| region without faces (the client, `nostd`) | the dial role's row inline (`FaceSlots = [DirectFace; 1]`) | unchanged: no second place exists |

The step keeps what section 3 keeps for the put lane: the rows are walked with no lock in the
order of the places, and a new link's bound, kind and place parts are written before its
bring-up's fence.

### 7.2 What goes (bodies **L**, peer / api, at `e05fe3eebb`; owner bytes are the lines inlined into the named callers)

| body | peer | api | goes how |
|---|---:|---:|---|
| `once_rows` lines in their callers (the made byte read, the value's index): `drop` of the session 158, `look` 89, `walk_dues` 86, `seat_wait` 79, `let_go_links` 69, `open_links` 62, `make_row` 59, `session_turn` 52, `zp_read` 51, `pump` 45 and the rest | 915 | 1,033 | the made byte goes; a row is reached at `base + at * stride + row_at`, the face table's `Strided` math. What stays is the walk's read of the marks word it reads now **M** |
| `<LentOnceRows as RowStore>::row` | 31 | 31 | the pump's `get` is the stride's |
| `with_dial_row`, `UnmadeFaceSlots`, `ArenaPlan::lay_direct_faces`, `ArenaPart::DirectFaces`, `direct_faces_at` | **M** (inlined into the open) | **M** | one part laid out, the dial role's row made in its block by the place maker |
| `make_face_row` | in `make_row` | in `make_row` | the block's maker writes the row as it makes the place |
| on use: `OnceRows::counted`, `made` (the exchange, the loser's `let_go`), `OnceRow::drop`, `count_face_rows`; `Allocated::place`'s second column | not linked | not linked | one column and one allocation; **M** on `pico-default` |
| `face_table` lines (`release` 77, `split_mut` 73, `get` 33, the walks' `next`, `take_row` 120) | 947 | 1,106 | stay in b2 (the table's code is the same over a longer stride); b1 takes the kind column's lines out of them (section 8) |

### 7.3 zenoh-pico for the same work (**L**, pin `6a881c21dad1`)

| work | zenoh-pico | bytes |
|---|---|---:|
| a peer kept, one allocation a node | `_z_transport_peer_unicast_add` | 322 |
| the node's element functions | `_z_transport_peer_unicast_clear`, `_common_clear`, `_unicast_copy`, `_common_copy`, `_elem_clear`, `_eq`, `_size` | 354 |

### 7.4 Targets and RAM

| image | target | why |
|---|---|---|
| `pico-peer-coop` | -250 to -600 | the made byte's reads (part of 915 **M**), `row` 31, the second part's layout and maker |
| `pico-api-coop-nostd` | -300 to -700 | as peer, over 1,033 |
| `pico-default`, DLL | -150 to -400 **M** | one allocation and one column a place, no exchange |
| `pico-client-coop-nostd`, `nostd` | 0 | none of it linked |

RAM: region form, the made bytes (`face_sets`) and the second part's padding go; the block's padding
to `ARENA_ALIGN` comes once a place instead of twice, `LentOnceRows`' three words go and the pump's
view keeps two (base and stride; the count is the face table's) **R**, at most 0. On use, one column
of a pointer a place goes (8 B a place of `MAX_FACE_SETS`) and one allocation a place (its
allocator's header) **R**. The sizes of `FacePlace` and `DirectFace` are **M** (the ignored test
`print_the_fields_of_a_face_row`).

## 8. WP-1b, step b1: one kind column, after b2

With the row at its place's address, `FaceTable::kind` reads the place's kind from the row's marks
word (kind bits beside the walk's), so the table carries no column of its own and no generic one:
`PlacedRows<Option<FaceKind>, N>`, its `make_to` and `pop` lines in `fill` and `release`, and the
pump's bound of the walk go, the table's end (the last place held) standing for both. The walk mark
`hold_face` writes stays (section 4.1). Target -150 to -350 / -250 to -500 (section 4.1).
