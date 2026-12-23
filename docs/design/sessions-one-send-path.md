# One send path for a session's messages

Status: in progress, 2026-12-11.

**Superseded for the zenoh-pico preset** by `docs/design/session-pico-preset.md` (2026-12-09): a
build of the preset compiles no lock form (its stage 1). What this note says of the lock form
(sections 2 and 4a) holds only in a build that names `face-send-places`; its stages on the bodies
both forms share continue as stage 3 of that note.

The design of the sessions lane that sends every message the session originates by one path: a
put, a get, a reply, a declaration and the replay of the declarations to a new face. It is the
first row of section 6 of `docs/design/like-for-like-size-path.md` for the send half; the read half (one
turn over the faces) is another lane's. Figures marked [measured] are read from the listings of
main `74b76f732` (`size_ledger_gate.py --explain --lines '.'`, cases `pico-api-coop-nostd`, the
C01 proxy, and `pico-client-coop-nostd`), by whole body; figures marked [estimate] are this
note's, and each stage's reading after it lands replaces them.

## 1. What the send cells of C01 held

`like-for-like-size-path.md` section 6 counted the send path as four cells, 80,847 B against zenoh-pico's
13,932 [measured]. Those cells were cut by name and owner, and some of what they took is not a
send: `Session::hold_leg` 3,163 (a get's pending row), `hand_ended_gets` 2,243 and
`retire_gets_by` 1,965 (a get's callbacks), `make_get_call` 753, together 8,124 [measured]. This
note counts the send path by body, in layers, and the stages below are sized against that count.

## 2. The send path today, by layer [measured]

| layer | what it does | api | client | zenoh-pico |
|---|---|---:|---:|---:|
| L1 operations | decide what a put, a get, a reply or a declaration sends: `get_on` 7,826, `put_on_faces` 7,097, `answer` 1,329, `decide_put` 1,316, the replay's transfer and announce | 26,307 | 5,930 | `_z_write` 361, `_z_query` 1,186, `_z_send_reply` 566, `_z_interest_send_decl_*` 3,027, `_z_interest_push_declarations_to_peer` 251 |
| L2 walkers | which faces and groups a message goes to: `GroupFace::tell` 1,492, `GroupNotes` 1,361, `put_on_group_rows` 750, `Legs::tell` and `own` 1,116, `mark_faces_up` 367 | 6,439 | 252 | none: `_z_send_n_msg` 397 picks the transport |
| L2 lock form | plans written after the session's lock and answers kept for a link with no room (`wz_plans`; the answers kept are now in every build that answers queries, in every form): `write_leg` 5,160, `send_answers_owed` 3,820, `told_of` 3,798, `write_plan` 3,041, `Told::delta` 2,172 | 22,786 | 0 | none: one transmit lock |
| L3 per-link writes | one message over one link: `LinkLeg::send_as` 2,128, `ControlMsg`'s `send_to` 1,502, `send_owed` 1,163, `GetSend`'s 1,083, the answer's 1,162, `send_interest` 296, beside the transport's `PlaceState` and `TxRoute` | 19,376 | 10,834 | `_z_transport_tx_send_n_msg` 1,365 and the batch, fragment and link sends: 3,736 |
| L4 encoders | the lent writers: `RequestWriter::write_layout` 4,434, `LentDeclaration::lay` 1,664, `lay_push` 1,658, `MsgPutWire::write_printed` 1,647, the response writer 2,735 | 21,048 | 7,935 | `_z_*_encode` |

L4 is the new codec lane's. The lock form stays: the owner's delegated ruling of 2026-12-01
(`docs/design/one-session-core.md`, 3.8 and 3.8.1) keeps a send lock per face and refused one
send lock per transport for its head-of-line blocking across faces, and fixed the mechanism: the
route decided into a bounded plan under the session's lock, the lock let go of, and each face's
leg written under that face's own send lock. Its size is not a reason to fold it. What this lane
takes out of it is what the form holds twice or by accident (section 4a). This lane takes L1, L2,
the session's half of L3 and that part of the lock form.

**What this lane can reach.** Stages 1 to 5 and L1 to L4 of section 4a sum to about -8,500 to
-13,000 on the api case and -200 to -1,000 on the client [estimate]: about a tenth of the
sessions area's C01 share (-96,459). The encoders (21,048) are not this lane's.

## 3. Target structure

zenoh-pico sends every network message through one function
(`vendor/zenoh-pico/src/net/primitives.c` @ `_z_send_n_msg`), which picks the transport and
hands the message to its transmit, which encodes it once
(`vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_tx_send_n_msg`). wz keeps its
forms (a face's own send place, a room wait with nothing held, a plan where a read task steps the
faces beside the program's calls) and makes each layer one body:

1. **One message value.** What the session sends a link or a group is a value of one type, its
   texts borrowed: a change of the declarations (`ControlMsg`), a Push (`LinkLeg`), a Request
   (`GetSend`), a reply or a Final. An operation builds the value and names the faces; it writes
   nothing itself.
2. **One write of it to a link and one to a group.** A link is written the value by one body over
   its actions, the room asked and its refusal read once there (today: `LinkLeg::send_as`,
   `ControlMsg`'s `send_to`, `GetSend`'s, the answer's, `send_owed`,
   `send_final_reserved`); a group is written it by one body over its send part, in the group's
   own words (today `tell_group`, instantiated once for a change told now and again inside a plan's
   write).
3. **One walk of the faces per form.** The faces a value goes to are walked by one body per form:
   the put's walk (`on_face_legs` under `until_room`) and the plan's write (`write_plan`) share
   one room wait.

The prepared put (`Session::put_prepared`, `put_prepared_group`, `PreparedPuts::keep` and
`keep_group`) stays as it is: a put that reads a prepared plan sends the Push it holds through
the same walk, with nothing of the session taken. No stage moves a body on that path into a call
it did not make, and none adds a lock or a take to it.

## 4. Stages

Each stage is one commit or a short series, checked by the crate's compiler in the forms it
moves, and read by the size ledger once it lands; its reading replaces the estimate.

| stage | change | files | api [estimate] | client [estimate] |
|---|---|---|---:|---:|
| 1 | **One body tells a group a change.** `tell_group` takes the group's send part as `&dyn GroupPush` and is held out of line, so a change told now (`GroupFace::tell`) and one a plan's write tells (`GroupTx::tell`) run one body; today the second is a copy inlined into `write_leg` (1,219 B of lines the two share [measured]) | `engine/group.rs`, `engine.rs` (two signatures) | -1,000 to -1,300 | 0 (no group) |
| 2 | **One write of a session message to a link.** One value of the four kinds and one `send_to` over a link's actions that asks the room and reads its refusal once, in place of five bodies that each set the room ask, take the refusal and restore both | `engine/replay.rs`, `engine/direct.rs` (`send_owed`, `send_final_reserved`), `engine.rs` (`GetSend`, `LinkLeg`) | -1,500 to -2,500 | -200 to -500 |
| 3 | **One room wait.** `until_room` one body over the pass it is handed, which the put's walk and the plan's write each copy inline today: `write_plan` and `put_on_faces` hold 1,882 B of the same lines [measured] (`room_wait.rs`, `handed.rs`, `faces.rs`) | `engine/room_wait.rs` | -1,300 to -1,800 | 0 to -200 |
| 4 | **One leg body for every face a get asks.** A get's legs to its links, its groups and the session's own queryables written through one leg body, as `hold_leg` already holds each | `engine.rs` (`get_on`) | -2,000 to -3,000 | 0 (no query) |
| 5 | **A put's tail after its take in one body.** The groups' send, the plan kept and the prepared put kept, after the take that decides a put (`put_on_faces`) | `engine.rs` (`put_on_faces`) | -1,000 to -2,000 | 0 to -300 |

Stage 3 runs on every put that waits for room. A call it adds per pass is measured by the
performance lane's put cells before it lands, and the stage is dropped if a cell reads worse.
Stages 4 and 5 are sized from the bodies' totals; each is read line by line before its commit,
and its row here is revised then.

## 4a. The lock form: what it holds twice

Inside the ruling's structure, these are copies of one fact or of one mechanism, each read from the
listing by the lines two bodies both hold [measured]. None changes what is decided under the
session's lock, what is written under a face's send lock, or the order of either.

| step | what is held twice | files | api [estimate] |
|---|---|---|---:|
| L1 | **Which faces owe, held twice.** The store's heads named the place each held reply goes to, and the store answered from them whether any was held (`OwedAnswers::any`), whether a place owed (`owes_at`) and the next place that owed (`next_place`, 1,204 B, 1,002 of them one `.min()` over the heads unrolled over every head the store can hold); the face's mark beside its send place (`RefusedMark`, with the store's `refused_rows` count) said the same of a refused Request's Final. Now the face's mark is the one owner of whether the face owes (`owed::OwesMark`: a bit for the Final its place keeps, set under the place, and one for the replies the store holds for it, set under the store's lock) with one count of the faces marked; the next owed place is one walk of the marks, and a reply or a Final that goes behind what is held asks its face's mark. Deleted: `OwedAnswers::next_place`, `OwedAnswers::owes_at`, `OwedAnswers::any` and the store's word of it, and the merge of the two looks in `next_owed_place`. No table or copy is added to the engine | `engine/owed.rs`, `engine/direct.rs` | -1,300 to -1,600 |
| L2 | **The send of the held replies.** `send_owed_at` and `send_owed_before` each carry the loop that sends a place's held replies in order (609 B of lines both hold); one body takes the place, the link's actions, the room ask and, for the second, the query to stop at: `Session::write_owed` (with L3) | `engine/direct.rs` | -450 to -600 |
| L3 | **Three holders of a Final owed to a face.** A Final unsent in its query's row (`QueryPlane::send_unsent`), the Final of a Request refused for want of a row in its face's send place (`RowSend::refused`), and the held replies. Their sends repeat one sequence (the face's place held, the room ask from `owed_spent`, `answers_unsent`, a group's `offer_final` or `send_final_reserved`, the expiry counted) in `send_owed_at` and `send_unsent_final`: one body sends an owed Final, `Session::write_owed`, the body of the held replies' sends (L2) too. The refused Request's Final stays in its face's send place, one a face: a head of the owed store would make it compete with the replies for the store's `MAX_PENDING_REPLIES` heads, so a Request refused while they are taken would end in its requester's timeout again (ruling D1), what the place in `RowSend` was made to avoid. Whether the face owes it is L1's mark | `engine/direct.rs` | -300 to -600 |
| L4 | **The copy into a plan and its read back.** `told_of` (3,798) and `Told::delta` (2,172) walk the same change's texts each its own way (585 B of lines both hold); the plan keeps its owned copy, as the ruling has it, through one walk of the texts over a `&mut dyn` holder | `engine/replay.rs` | -300 to -500 |
| L5 | **Which link a face holds, counted twice, and which faces a publish reached, kept as a column.** A plan's leg kept a count of the face's links of its own (`FaceLegs::link`, moved as the link was dropped) beside the face's gate, whose generation moves as the read retires the link and as the next is placed; a leg now keeps the gate's generation (`FaceGate::link`). A publish read which faces its take reached off a word of each face (`up_at_take`, the last take that found it up), so a later take that reached a face handed it to every earlier publish, one on a set that named no such face among them, and one decided before the face's link was dialled again. The take's faces are now the publish's own set on its stack (`Session::faces_reached`), and the face keeps only the first take that can have found its link (`up_from_take`). Deleted: `FaceLegs::link`, `link_changed`, `link_now`, `on_its_link`; `mark_faces_up`'s writes of the face table | `engine/plan.rs`, `engine/direct.rs`, `engine.rs` | -50 to -150 |

L1 and L2 run on the read's path to an owed place only, which a session reaches when a link had
no room; L3 the same. L4 runs once per change an operation plans.

## 5. Files shared with the read lane

The read lane takes the turn over the faces in `engine/direct.rs` (`look`, `link_wait`,
`row_turn`, `DirectSink`, the dispatch). This lane touches, in that file, `send_owed`,
`send_final_reserved`, `send_answers_owed` and its helpers (stage 2), and `write_leg` only
through the call stage 1 changes. Each stage that touches `direct.rs` names its functions to the
read lane before its commit.
