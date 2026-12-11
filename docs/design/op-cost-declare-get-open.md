# The instructions of one declaration, get and open against zenoh-pico (lane opcost-1209)

Status: design, 2026-12-09, on `origin/main` `a65c97f3d8`. Section 1 is read from one run of
`scripts/pico-compare.sh opprofile` made by the main session on that tree (run
`host-20261209T140137-2745300`: tcp, 8 B, arm W the pico ABI as the size gate's
`pico-client-coop-nostd` ships it, arm P zenoh-pico of the pinned submodule, both peers). Each figure
is the instructions (callgrind `Ir`) of the run of the larger count less the run of the smaller, over
the difference of the counts, so what the two runs share (the open, the lease, the loop) cancels.
Nothing in this note was measured by this lane; each step says the run that decides it.

## 1. The reading

The inclusive instructions of the probe's operation function (`scripts/host-bench/op_probe.c`), per
operation; a declaration is a declare and its undeclare:

| op | W | P | W/P | W in `publish_verdicts` | its calls | W less it | W/P less it |
|---|---:|---:|---:|---:|---:|---:|---:|
| declare-pub | 21,638 | 11,278 | 1.92 | 10,108 | 5.00 | 11,530 | 1.02 |
| declare-sub | 22,934 | 14,264 | 1.61 | 6,340 | 3.00 | 16,594 | 1.16 |
| declare-qbl | 23,088 | 13,853 | 1.67 | 6,340 | 3.00 | 16,748 | 1.21 |
| open | 59,249 | 48,794 | 1.21 | 14,370 | 28.74 | 44,878 | 0.92 |
| get | 15,785 | 11,656 | 1.35 | 252 | 7.00 | 15,533 | 1.33 |

`publish_verdicts` (`crates/wz-capi-coop/src/engine.rs`, `Declarations::publish_verdicts`) is the
walk every hold of the session runs as it lets the lock go when what a write filter's verdict is read
off moved (`VerdictInputs`). A declaration and its undeclaration move the declared epoch in every
hold they take, so each of those holds walks; a get moves nothing a verdict reads, and its seven
holds return at the compare (36 instructions each). Its own instructions, without its callees, are
9,530 of declare-pub's 10,108: about 1,900 a walk, nearly all of it in the function itself.

## 2. The structure that makes the difference

A walk writes a word at every place of the write filters' table, a row's word where a row stands and
`0` where none does (`crates/wz-session-core/src/filter_verdicts.rs`, `publish_rows`), for the
verdicts (`FilterVerdicts`) and again for the plain ways (`FilterWays`). The table has a place for
each publisher, querier and matching listener the build bounds (`FILTER_ROWS`, 100 + 16 + 16 = 132 at
the defaults, `deploy/Kconfig.limits`), so a walk is 264 stores whatever stands: the disassembly of the
shipped library's `publish_verdicts` ends its loop at a compare with `0x210`, 132 words of four bytes.
The bench holds one publisher at most; a walk costs the bound and not the rows.

zenoh-pico keeps each filter's state in the filter (`vendor/zenoh-pico/src/net/filtering.c` @
`static void _z_write_filter_ctx_update_state(_z_write_filter_ctx_t *ctx) {`) and walks the filters
the session holds, a list of the ones declared, when a local entity comes or goes
(`vendor/zenoh-pico/src/net/filtering.c` @
`for (_z_write_filter_registration_t *registration = session->_write_filters; registration != NULL;`):
its cost is the filters that exist, never a bound.

## 3. The target structure

A walk costs the rows that stand. The words keep the meaning they have (each place holds its row's word,
or `0`), and a put still reads one word with nothing taken. What changes is how a walk reaches the
places it must clear: it keeps the set of places it left a word other than `0` at (a bit a place,
`FILTER_ROWS` / 32 words), writes the words of the rows that stand, and clears only the places the
last walk wrote that no row stands at now. A place no walk wrote holds `0` from the table's making, so
the words after a walk are what the full pass wrote. The set is written and read under the session's
lock alone, by the walk; its words are atomics only so that the structure the puts read with nothing
taken stays `Sync`.

This is the cost model zenoh-pico has (a walk is the filters that exist) without its structure (a
filter's state written by each event that moves it, under the filter's own mutex): wz keeps the one
writer of every word, the hold that lets the lock go, which is what lets a put read its way with
nothing taken.

## 4. Steps

Each step is one commit, measured against `a65c97f3d8` with the same command, and taken back if the
operations it names do not go down.

1. **The walk writes the rows that stand** (`filter_verdicts.rs`: `publish_rows` and the written
   places of `FilterVerdicts` and `FilterWays`). Expected from section 1: about 1,750 of the 1,900 of a
   walk, so declare-pub down by about 8,700, declare-sub and declare-qbl by about 5,200, open by the
   walks it runs. Measure: `scripts/pico-compare.sh opprofile` with ops
   `declare-pub,declare-sub,declare-qbl,open`, on this lane's tip and on `a65c97f3d8`.
   Measured on `e9b9e42b93` (W against P of the same run, instructions per operation): declare-pub
   12,831 / 11,437 = 1.12 (was 21,636, 1.92), declare-sub 17,093 / 14,425 = 1.18 (was 22,931),
   declare-qbl 17,246 / 14,015 = 1.23 (was 23,087), open 50,291 / 49,936 = 1.01 (was 62,831). Kept.
2. **Read again after step 1**, from its run: declare-sub and declare-qbl (1.16 and 1.21 less the walk:
   the entity's row, its key's declaration and the two sends of `announce`, against
   `_z_declare_subscriber`), and get (1.33: the reply's read and the stages
   `scripts/host-bench/op_stages.tsv` leaves unclassified on W). Each is designed here before it is
   written, from the call tree of that run.

## 5. What another lane holds

The lane that sends a bare put with nothing of the session held adds a prepared put a place to the same
walk (`PreparedPuts::forget_all` over `FILTER_ROWS` slots). When the two meet, its forgetting reads the
same written places, so it too costs the rows that stand.

## 6. The send path of one message

The coordinator gave this lane the send path of every message (put, declaration, get request): from
the session's dispatch (`SessionLinkActions::dispatch_network_message_in`) through the transport's
write (`TxRoute::write`), the send place (`PlaceState::push_within`) and the link's transmit ring
(`crates/wz-session-core/src/tx_ring.rs`, `crates/wz-session-core/src/link/records.rs`,
`StreamFlow` in `crates/wz-runtime-coop/src/stream_link.rs`). Its yardstick is the instructions of
one message against zenoh-pico's `_z_send_n_msg`
(`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg(`).

### 6.1 The reading

One put is one message. Its send costs W 2,341 instructions and P 1,584; a declaration's message
costs W about 2,450 and P about 1,525, a get's request W 3,072 and P 2,148 (the same run as
section 1). The put's stages, in instructions:

| stage of one put's message | W | P |
|---|---:|---:|
| layers above the place (`send_as`, the dispatch, `TxRoute::write`) | 461 | - |
| the place's own body (`push_within`, `claim`, the batch's counts) | 429 | 175 (prepare, finalize) |
| the encoding (`write_wire`, the frame's VLE) | 259 | 820 (message and frame) |
| the room (`frame_room` to `StreamFlow::room_for`) | 288 | 105 (the tx mutex) |
| the hand-over (`StreamFlow::hand_over`) | 768 | 191 (the link's send) |
| of which the walk of what is owed (`write_owed`) | 465 | - |
| of which the socket's write | 97 | 71 |

W encodes in fewer instructions than P. The room and the hand-over together are 1,056 against
P's 296, and they are where the transmit ring is walked.

### 6.2 What makes the difference

A message takes the ring's hold ten times (`TxRing::with_book`, `take_hold` ten calls a put): the
room asks whether anything is owed (`first_mark`) and then reserves; the hand-over finds the
reservation again by its place (`resume`), checks it again for its bytes (`bytes_mut` through
`holds`), publishes it (`publish_marked`), and then `StreamFlow::write_owed` walks the ring from its
first record as if it knew nothing of the record just published: `first_mark`, `begin_take`, the
socket's write, `end_take`, and `first_mark` again to learn that nothing is left. Each walk settles
the book again (`Book::settle`, seven calls a put) and finds the first record again (`Book::first`,
five). zenoh-pico locks its transmit mutex once, writes the message into its one buffer and writes
the buffer to the socket (`vendor/zenoh-pico/src/transport/common/tx.c` @
`_z_transport_tx_mutex_lock(ztc, true);`).

### 6.3 The target structure

One pass over the ring per message, each fact found once:

1. **The room and the lend are one take of the ring** (`TxRing::reserve_clear`,
   `TxRegion::lend_clear`): the reservation is made, and whether a record is owed read, under one
   hold. What is owed is walked first only where something is.
2. **The record is written by the pass that publishes it** (`TxRing::publish_through`): the
   hand-over takes its reservation back with its bytes in one take (`TxRing::resume_with`), seals
   and publishes it, and where it leads and no reader is taking, the same take makes the hand-over
   its reader; the bytes go to the socket, and one more take settles what the socket took and says
   whether anything is still owed. `write_owed` runs only where the record did not lead and
   something is owed, or the framing owes a unit of its own.
3. **The layers above the place.** Read again once 1 and 2 are measured: each message sets the
   place's frame bounds and its numbers' ring again (`frame_by`, `on_ring`, `size_next_frame`) and
   asks the dispatch's policy questions again; what a link's establishment settles is set once there.

Measured on `35a7ead3f7` against `e9b9e42b93` (instructions per operation, W against P of the same
run): declare-sub 17,093 to 16,113 (16,113 / 14,426 = 1.12), declare-pub 12,831 to 12,341 (1.08),
declare-qbl 17,246 to 16,267 (1.16); put 3,987 against 2,539 (1.57) and get 15,705 against 11,822
(1.33), not run on the base. A put's message went from 2,341 to 2,096 (`send_as`): the room from
288 to 234 and the hand-over from 768 to 577. Kept.

A message then takes the ring's hold four times, not ten. Steps 1 and 2 are one commit (they share
the ring's new operations and the stream link's two holds), measured with `put,declare-sub,get`
against the tip before it; 3 is designed after.

### 6.4 The cells that judge it

Host instructions per operation (`scripts/pico-compare.sh opprofile`) for put, the declarations and
get, and the MCU's put (the mps2-an385 execution trace of the speed matrix,
`docs/mcu-speed-matrix.md`): there W runs 10,790 instructions a put against P's 8,596, its network
stack and driver within ten of P's, the difference in the library (the wz crates about 3,550 against
zenoh-pico's 1,157, its heap's 310 and the system library's 593). The put crosses twelve layers on
W, from the publisher's write to the link's send of the slot, each 60 to 310 instructions; step 3
reads them against that trace as well as the host's.

## 7. Step 3: a leading frame leaves from where it was written

### 7.1 Measured basis

The flat profile of a put on `35a7ead3f7` (callgrind self instructions per put, the difference of
the 12,000 and 2,000 put runs) puts about 550 instructions a message in the transmit ring's
bookkeeping: `publish_through` 141, `resume_with` 65, `Book::first` 87, `Book::settle` 75 (five
calls a message), `reserve_clear` 60, `Book::reserved` 38, `take_hold` 25, `lend_clear` 36. The
layers above the place (`dispatch_network_message_in` 189, `send_as` 148, `TxRoute::write` 119,
`push_within` 224) recompute what the link's negotiation settled in 30 to 60 of theirs; the rest is
the message's own work. zenoh-pico writes its one buffer to the socket under its transmit mutex and
keeps nothing it wrote (`vendor/zenoh-pico/src/transport/common/tx.c` @
`static z_result_t _z_transport_tx_send_n_msg(`).

### 7.2 What makes the difference

A frame that leads an empty ring is still booked as a record the whole way: reserved, found again by
its place (`resume_with`), published, found again as the first record (`Book::first`), taken, and
the book settled after each. The record exists so a reader that comes later finds the bytes; a frame
the stream takes whole as it is handed back is read by no later reader. And the book is settled again
by each question it is asked (`first`, `reserve`, `leads`), though each change that leaves a record
gone (`forget`, `took`) settles it already.

### 7.3 The target structure

1. **A leading reservation is written before it is published.** The hand-over takes the reservation
   back, and learns whether it leads, in one take of the hold (`TxRing::hand_through`). A record that
   leads is the oldest and still the writer's, so no reader can take it: where no reader is taking,
   the hand-over seals it and hands its bytes to the stream where they lie, and one more take either
   lets the record go (the stream took it whole) or publishes it with what the stream took counted
   as taken (`Book::part`), the rest owed. A record that does not lead is published as before. Two
   takes a message where there were three, and the record never walked as the first one.
2. **The book is settled once, by the change that leaves a record gone.** `Book::first`,
   `Book::reserve` and `Book::leads` read a settled book: every operation that marks a record gone
   settles before it lets the hold go, which is the book's invariant, held by a test of each.
3. **The layers above the place** (the negotiation's send plan, 6.3 item 3) follow, judged on what
   1 and 2 leave.

Measured with `put,declare-sub,get` on the host and the MCU's put, against `2a1fa7235c`.

## 8. Step 4: a get's issue and its end each in one hold

### 8.1 Measured basis

A get takes the session's lock seven times on `35a7ead3f7` (callgrind calls a get, the difference of
the 1,200 and 200 get runs): twice in its issue (`Session::get_on`: the hold that plans the legs,
and a second that only ends the asker's own leg), once each where its reply and its Final are read
(`DirectSink::record`, `Session::hand_admitted`), and three times where the ended get is handed out
(`Session::hand_out_ended_gets`: the hold that takes its held reply, the hold that retires it, and a
hold that finds no other). Each hold's let-go costs about 110 instructions (`LiveCore`'s drop:
the dues and the verdicts it publishes), the second issue hold 220 with the asker's end it makes.
zenoh-pico locks its session once to register the query (`vendor/zenoh-pico/src/net/primitives.c` @
`_Z_CLEAN_RETURN_IF_ERR(_z_session_mutex_lock_if_open(zn), _z_keyexpr_clear(&ke_query);`) and
once where the Final is read (`vendor/zenoh-pico/src/session/query.c` @
`z_result_t _z_trigger_query_reply_final(_z_session_t *zn, _z_zint_t id) {`).

### 8.2 What makes the difference

The issue holds its second hold because the links' legs are not known to be the get's last where the
build joins groups: the last leg would take the asker's own leg, but a group may still be asked, so
the asker's leg is ended in a hold of its own after the walk of the groups, though the session joined
none. And the hand-out of an ended get lets the lock go between finding the get, retiring it and
finding that no other is ended, each a fresh take.

### 8.3 The target structure

1. **Whether a group is asked is decided in the first hold**, with the faces: where the session
   holds no group the get reaches, the links' last leg is the get's last and takes the asker's own
   leg, and no hold follows. A group joined after that hold is not asked, as a face that came up
   after it is not.
2. **The hand-out finds the next ended get in the hold that retires one**: the walk ends in the
   hold that finds none left, not in one more take.
3. **The faces are walked once a leg**: the face found to learn whether a leg is the last is the
   next leg's, so a get of F faces walks them F + 1 times, not 2F + 1.

Measured with `get` on the host, against the tip before it.

## 9. Step 5: an options default is one copy of an image the compiler composed

### 9.1 Measured basis

`z_get_options_default` costs 322 instructions a get on `2a1fa7235c` (the 1,200 and 200 get runs),
320 of them in the one writer (`option_defaults::write_defaults`); zenoh-pico's costs 38, its fields
written by name (`vendor/zenoh-pico/src/api/api.c` @
`void z_get_options_default(z_get_options_t *options) {`). Every `*_options_default` door pays the
same writer, so the querier's (322) and a put's are the same shape.

### 9.2 What makes the difference

A row is a list of the fields whose default is a value of their own; the writer zeroes the struct
and then walks the list at every call, one copy of a width it reads at run time (a `memcpy` call)
for each field, eight for a get, after the walk of the embedded structs' lists. What the defaults
are is known when the crate is compiled: the walk composes, at every call, bytes that never change.

### 9.3 The target structure

1. **A row holds its struct's default bytes**, composed when the crate is compiled (`image!`): zero,
   the set of each embedded struct laid at its offset, then the struct's own set over them, as far as
   the last byte a default lays. The presets stay the source: each still held to its field's type and
   offset, and a set still shared by the structs that embed it; only the composing moves from the call
   to the compiler.
2. **The writer copies the image once and zeroes the rest**: two calls of a fixed shape whatever the
   row sets; for a struct the program sizes, no further than its `struct_size`, which it keeps. A
   struct grows only at its end, so a program's struct ends where a field of this build's does and the
   image cut there lays no field in part.
3. **The size is stated beside the change**: the images replace the preset lists (twelve bytes a
   field) and the writer's walk; the shipped library's text and rodata before and after are in the
   commit.

Measured with `get` on the host, against the tip before it.

## 10. What is left of the get, measured at `9e3dd95d61`

### 10.1 Measured basis

The get costs W 14,884 and P 11,825 instructions an operation (`get`, the 1,200 and 200 runs,
`9e3dd95d61`). The caller's thread spends W 6,288 and P 4,202 (`op_get`), the read thread W 8,435
and P 7,461 (`Session::pump` against `_z_background_executor_inner_run_forever`). By stage:

| stage | W | P | W - P |
|---|---:|---:|---:|
| the request's send: frame, encode, hand-over to the socket | 2,833 | 2,150 | +683 |
| the door: options read, closure adopted, key and session read | 743 | 170 | +573 |
| the issue around the send: plan, legs, faces, the hold's let-go | 1,401 | 865 | +536 |
| the get's place: its row and its key (`hold_leg`) | 783 | 471 | +312 |
| the read of the two frames: socket, frame walk, record pull | 2,670 | ~2,150 | ~+500 |
| the decode of the reply and the Final | 1,849 | 1,595 | +254 |
| the reply and the Final handed to the program (`record`) | 3,605 | 3,306 | +299 |

The encode itself is the cheaper on W (`write_layout` 832 against `_z_network_message_encode`
1,186): what the send costs beyond it is W ~1,900 against P ~760. zenoh-pico locks its transmit
mutex, writes the frame header where no frame is open, encodes, flushes and unlocks in one body
(`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(`).
W crosses eight bodies, each deciding again what the message is and where it goes:

| body | Ir |
|---|---:|
| the face's lend of its wire (`lend_on`, `lend_wire`, `LendInto`, `GetSend::send_to`) | 237 |
| the session's dispatch (`SessionLinkActions::dispatch_network_message_in`) | 177 |
| the route's write (`TxRoute::write`) | 119 |
| the place's push (`PlaceState::push_within`, `IoOf`, `batch_from`) | 457 |
| the link's room and slot for the frame (`wait_for_room_lent`) | 171 |
| the frame header's number (`write_vle_u64`) | 106 |
| the encode's own frame (`store_tx`, `multicast_tx_request`) | 76 |
| the batch's send (`send_batch`, `emit_on_link`, `hand_over`) | 188 |
| the ring's record of the frame (`hand_through` less the socket's 97) | 275 |

The same path carries every put and every declaration, and the attribution of the put's growth
since `e359527c85` (the host CPU lane's) lays it in the same bodies.

### 10.2 What makes the difference

1. **A message crosses the send path's layers one at a time**: each is entered through a trait
   object or a generic of its own (`dyn WireWrite`, `dyn PushIo`, `BoxedLinkDriver`), and each
   reads again what the message is (conduit, reliability, deadline, window, reservation) and where it
   goes (the conduit's link, its terms), all of which are settled for the link before the message.
   The bodies were joined into one each for the size of the build (one body for every place),
   which is what a call through them pays for.
2. **The door builds the get twice before the engine reads it**: the options into a shape, the
   shape and the key into a source, the source into a request, each moved by value.
3. **The get's place** copies its key into a block of its own (`key`, 248) where zenoh-pico keeps
   the declared key's alias.

### 10.3 The target structure and the decision it needs

The send path is the largest and is every operation's: a link's send body that holds the link's
terms (its conduit's lane, numbers and room) from the link's establishment, entered once with the
message's encoder, which reserves the frame in the link's ring, writes the header and the message
there and hands the frame over, with no layer between the session's dispatch and the ring. It
replaces the one-body-for-every-place form the size lane chose, so a host build carries a body per
link kind where it carries one; its text is the size lane's to judge before it is written. The door
and the place follow it: the door reads its options and key once into the request the engine
takes, and the place keeps the key's alias as zenoh-pico does.

Measured with `get`, `put` and `declare-qbl` on the host and the MCU put, against the tip before
each step.

## 11. The door and the get's place: not structures of their own

The door's 573 (`get_family` 311, `session_source` 220, the moved parts' read 114, at
`9e3dd95d61`) lies thin over the reads of the options and the key, no line above 40, so no one
structure makes it. The get's place copies the key (`BudgetKeys::key` 248), as zenoh-pico copies it
into its pending query (`vendor/zenoh-pico/src/net/primitives.c` @
`_Z_CLEAN_RETURN_IF_ERR(_z_keyexpr_copy(&ke_query, &keyexpr->_inner), _z_drop_handler_execute(dropper, arg));`):
the same work, not a layer W adds. Neither is taken as a step; the send path is.

## 12. Step 6: the send path specialised by data

### 12.1 The decision

A link's send is not compiled once per kind of link (text a body per kind), and not left as eight
bodies that each read the message's lane again: the terms a link's send reads are settled into one
record when the link is established, and a message is written by one body that reads that record.
A call through a trait object stays only where a batch leaves (its reservation in the link's ring
and its hand-over), once a batch, none a message that joins one. The place keeps its one body (the
size the one body bought stays), and loses the calls through its adapter that each message made.
zenoh-pico's send is the same shape: lock, write into the buffer, count, and flush a batch
(`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(`).

### 12.2 The send path's own costs and where each goes

Self instructions of a get's request, `9e3dd95d61` (the trait-object adapter's own calls, `bytes`,
`began`, `capacity`, cost 24 in all: the adapter is not where the cost lies):

| part | Ir a message | after |
|---|---:|---|
| the ring's record of the frame: three holds (reserve: `reserve_clear`, `lend_clear`, `reserved`; lead: `hand_through`; hand-back: `hand_back`, `settle`, `first`, `first_mark`) | ~480 | the frame that leads reserved, written and handed back in the holds it cannot do without |
| the place's push (`push_within` 224, its claim 85, `send_batch` 83, `offer_lent` 60, `frame_room` 39, `batch_from` 27) | ~520 | the terms read from the link's send record; the room and the slot one reservation |
| the session's dispatch (177) and the route's write (119): the gate, the budget and ring, the reassembly bound, the conduit's priority, the lean flag, the deadline's waits, the place's budget and frame size set each message | ~300 | one read of the link's send record behind the gate; the place's terms set with it |
| the encode's frame (`store_tx` 66, `write_parts_in` 58) and the frame header's number (`write_vle_u64` 27) | ~150 | as now: the work zenoh-pico does too |
| the face's lend of its wire (`lend_on`, `lend_wire`, `LendInto`, `send_to`) | ~240 | the engine's, the host CPU lane's (`put_on_faces`, its closures) |

The place's `push_within`, the dispatch and the route's write show no file and no object in a run
with line tables (`CARGO_PROFILE_CAPI_NOSTD_DEBUG=line-tables-only`), while functions of the same
crate (`HeldReply::fill`, `read_response`) do. No crate's debug setting differs: these functions
are the ones the run-text link script lays into `.text.run` ahead of `.text`
(`crates/.cargo/capi-run-text.toml`, `wz-capi-pico/link/run-text.ld`), and callgrind maps that
section to no object, so it reads no line table for them. A line-level attribution of them needs a
measuring build linked without that script; step 1 is decided from the code.

### 12.3 The record and its contract

The step tried: the link's send record as `TxLimits`'s word of each class, which holds the budget
and the ring, holding the transport modes the handshake negotiated beside them: whether the link's frames carry
their priority (the conduit a message of a priority rides) and whether its messages leave lean. A
send reads both off the session's facts, each a hold of the facts' lock, on every message; it read
them in the one load of the word that answers the gate (`SendTerms`). The word is settled
where it was, at the link's establishment (`settle_tx_limits`), read only behind the data-send
gate, and withdrawn with it at a reopen; a word withdrawn between the gate and the read is the
gate's refusal. Every writer of a mode (the offer, the merge of the peer's, the cookie's restore)
wrote the settled word after the facts (`restate_send_modes`), so the copy never differed from
what it was taken from.

Measured and reverted: the step left the instructions where they were (put 3,832.3 to 3,830.2,
the get 14,880.0 to 14,880.7, the peer's answer 12,966.2 to 12,967.9, host opprofile against the
tip before it). The two holds of the facts it removed are short holds no one contends, and cost
next to nothing; the send record stays the budget and ring `TxLimits` held before.

What the record was not to take either, and why:

- the reassembly bound: its owner sets it at any time, and it is one atomic load already;
- the waits of a droppable and of a blocking message: the session's parameters, which do not move,
  read in place;
- the place's budget, ring and frame size, which the route's write sets on the place each message:
  stores of values the send holds in registers by then, so a record read in their place removes no
  work.

### 12.4 Steps and what each is measured by

Each a commit, measured with `put`, `get` and `declare-qbl` on the host against the tip before it,
and the shipped library's text; one that does not lower the instructions is reverted.

1. The send record settled at establishment carries the negotiated modes, read in the gate's load
   (measured: no change, reverted).
2. The room and the slot asked as one reservation, and the batch's hand-over as one call.
3. The ring's holds of a frame that leads, as few as its reservation and its hand-back need.

The text is expected to fall with each (per-message reads removed); it is measured, not assumed.

## 13. Step 7: a frame sent whole is one call of its link

### 13.1 What a frame pays that its own call does not need

Instructions a put spends on its frame's way through the place, inclusive of what each calls, per
put (`put-W-12000` less `put-W-2000`, over 10,000, the line-table run of `58f2a3506b`; the
functions the run-text script lays out show no file, so they are named by function):

| step | inclusive | self |
|---|---:|---:|
| the room asked of the link, its slot parked in the wire (`frame_room`) | 210 | 39 |
| the claim: the link resolved again, its driver held again, the parked slot taken, a lease made of it, held to the budget, put down as an `OpenSlot`, recorded on the link for the conduit (`claim`, `lend_slot`, `lease_with_room`) | 109 | 97 |
| the send of the batch: the claim taken, the link that records the slot found by that record, the record cleared, the driver held a third time, the lease picked up again, the routing asked whether it moved, the frame handed over (`send_batch`, `offer_lent`, `emit_on_link`) | 630 | 160 |
| of which the link's own hand-over (`hand_over`) | 465 | 78 |

The record, the second and third resolution of the link and the lease put down and picked up
serve a batch that outlives the call that opened it: a window's, which the next message joins, and
one a link that cannot begin it yet leaves kept. A frame sent whole outside a window, in a build
whose link places keep no batch (the lend-only build, the C library's), leaves in the call that
wrote it, under its conduit's lock: every write of a conduit's record is made under that lock, and
a link is not retired under a hold of its driver, so nothing reads the record between its write
and its clearing in the same call. zenoh-pico's send is that call: under its transmit lock it
writes the frame into its buffer and hands it to the link
(`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(`).

### 13.2 The structure

A frame sent whole, outside a window and with no room its sender holds, is written by one call of
the place's lender (`BatchLend::send_whole`): the link the conduit routes to is resolved once and its
driver held once; the room and the slot are asked in one call of the driver
(`wait_for_room_lent`); the frame is written where the slot lies; and the slot is handed over in one
call (`emit_on_link`, which marks the line spoken, counts and disposes of the outcome as every
send does). Nothing is recorded or parked. A link that lends no slot with its room, a frame past
the slot, and every build that keeps a batch or aggregates links send as before. The place numbers
the frame, counts it and answers as it answers a frame it sent through the claim.

Expected, not measured: about 240 instructions less a frame (the record, two resolutions and holds,
the lease's put-down and pick-up, the parked slot, the claim's and the offer's layers); one frame a
put, a get's request and a declaration each.

### 13.3 The ring's holds (step 12.4.3)

The ring takes its hold four times a frame (`reserve_clear`, `lead_reserved`, `hand_back`, and
`first_mark` where the link asks whether it owes), each a flag's exchange and a store
(`take_hold` is 25 a put in all) and a walk of the book (`reserved` 38, `settle` 26, `first` 20).
Knowing at the reservation that a frame leads would remove one hold and one walk, about 40 a frame:
under the bar a step is taken for, so it is left until the steps above are measured.

### 13.4 Measured

The same run conditions on one host, base `86fe029b59` against the step, instructions per
operation of W (P unchanged within half an instruction):

| operation | base | step | change | frames the operation sends |
|---|---:|---:|---:|---:|
| put | 3,835.0 | 3,625.5 | -209.5 | 1 |
| get, the operation's side | 14,881.0 | 14,670.7 | -210.3 | 1 (the request) |
| get, the peer's answer | 12,968.1 | 12,542.1 | -426.0 | 2 (the reply and its final) |
| declare-pub | 11,946.0 | 11,517.0 | -429.0 | 2 |
| declare-qbl | 15,658.2 | 14,802.5 | -855.7 | 4 |
| declare-sub | 15,503.5 | 14,647.2 | -856.3 | 4 |

The step removes about 210 instructions a frame, near the 240 expected, and an operation saves
that once for each frame it sends: a declaration of a subscriber or a queryable, with its undeclaration,
sends four frames, which the call count reads directly (`send_whole` costs 42 of its own a call, 42 a put and 168 a declaration of either kind).
A publisher's declaration and undeclaration send two. After the step W/P is 1.43 for a put, 1.24
for a get and 1.23 for its peer's answer, and 1.06, 1.02 and 1.01 for the three declarations.

## 14. What is left of a put's gap, after step 7

A put costs W 3,625.5 against P's 2,540.0 (W/P 1.43), 1,085 more. Read from the inclusive run of
`58f2a3506b` (step 7 takes 210 off the session core's part of it and nothing elsewhere), per put:

| part | W | of it |
|---|---:|---|
| the engine's publish before the link's leg (`publisher_write` down to `put_on_links`, less `send_as`) | about 1,390 | `put_on_links` 313 own, `decide_put` 327 with `LinkRooms::behind` 110, two guards' drops 292, the dues 99, `fan_out_unheld` and `publish_filtered` 107, rows and verdicts 105 |
| the link's leg (`send_as` own) | 148 | |
| the session core's send (`dispatch_network_message_in` down to the hand-over), after step 7 | about 1,600 | the push's encoding 293, the room asked 171, the link's hand-over 465 with the ring's holds, the socket's write about 160 |

zenoh-pico's put spends about 300 between its API and its transport's send
(`_z_publisher_put_impl` 103 own, `_z_send_n_msg` 52, its write filter and the session's lock), and
about 2,200 in the encoding, the transmit lock, the buffer and the socket's write. The session core's
send is now within 1.0 to 1.1 of that; the gap left is the engine's publish, about 1,000 more than
pico's, which is the put's lane (step 12.4.3, the ring's holds, waits for the change the same lane
makes to the ring and the place, and stays at about 40 a frame).

## 15. The get after step 7: a step at each layer

### 15.1 Measured basis

The get at `56ef247d45` (pc5, the 1,200 and 200 runs) costs W 14,584 and P 11,836 instructions an
operation (1.23). The caller's thread spends W 5,988 and P 4,205 (`op_get`), the read thread W
8,435 and P 7,466. By layer:

| layer | W | P | W - P |
|---|---:|---:|---:|
| the door (`z_get` less `Session::get`; `z_get` less `_z_query`) | 745 | 172 | +573 |
| the issue around the send (`get_on` less `lend_on`; `_z_query` less `_z_send_n_msg`) | 2,058 | 1,339 | +719 |
| the request's send (`lend_on`; `_z_send_n_msg`) | 2,619 | 2,148 | +471 |
| the read's socket, frame walk and turn | 2,858 | 2,467 | +391 |
| the decode of the reply and the Final (`read_response`, `read_response_final`; `_z_network_message_decode`) | 1,849 | 1,599 | +250 |
| the reply and the Final handed to the program (`take_record`; `_z_handle_network_message`) | 3,728 | 3,400 | +328 |

### 15.2 What W does at each layer that zenoh-pico does not

1. **Every hold's let-go reads the inputs of two memos** (across the layers). A get lets the
   session's lock go five times (`CoreGuard::drop` 900 for 5 calls), and each let-go gathers the
   inputs of the session's due (`left_dues` 245, a tuple of six counters of five structures) and of
   the filters' verdicts (`publish_verdicts` 185, five more) to compare them with what the last
   let-go read. zenoh-pico's unlock is the unlock (`_z_mutex_unlock` 180 for the get's six). The
   lock itself is the cheaper on W (`RawLock` 99); the memos' reads are what W adds.
2. **The door moves the get three times before the engine reads it** (+573). `get_family` 312 of
   its own: the moved parts read (`GetMoved::of` 88), a `GetSource` built and taken apart into a
   `GetFor`, a request made of the options (`GetMoved::request`), and a `GetAsk` of it, each by
   value; `session_source` 108 of its own around them. zenoh-pico's door reads its options where
   they lie (`z_get_with_parameters_substr` 91 of its own).
3. **The issue is the one body of every get** (+719). `get_on` 582 of its own (`ask_legs`
   inlined): a query's parts copied (`QueryParts`), a `LegAsk` and a `GetSend` of ten cells
   written for whatever kind and reach the get has, the destination, groups, the router and the
   session's own queryables decided as data; the faces walked twice (`next_face_on` 234,
   `up_wire` 176, two calls each). zenoh-pico's `_z_query` 191 of its own and
   `_z_transport_get_peers_count` 140.
4. **The request crosses five bodies between the issue and the link's frame** (+471):
   `LendInto::on`, `GetSend::send_to`, `dispatch_network_message_in` 187 of its own,
   `TxRoute::write` 119, `push_within` 178, each reading again what the message is and where it goes
   (about 830 in all against zenoh-pico's locks and its own 370). The encode is the cheaper on W
   (`store_tx` 917 against 1,390).
5. **The read computes its link's due at each datagram** (+391). `LinkSession::due_ms` 162 for two
   calls (`TransportTimers::next_due_ms` 110), where zenoh-pico's read task reads no timer
   (its lease is a task of its own); the rest is spread over the read's own bodies (`receive` 412,
   `dispatch_datagram` 406, `pump` 393 of their own) against zenoh-pico's buffer compaction
   (`_z_unicast_update_rx_buffer` 571) and its wait (`_z_socket_wait_readable` 388).
6. **The reply's chain is read with the judging hook's general dispatch** (+250).
   `walk_chain_with` 746 (`ChainAdmission::show` 424 with `note` 209) against
   `_z_msg_ext_decode_iter` 608: each entry looked up against the rules of its carrier and noted
   by the one hook every message's chain is read with.
7. **The Final is handed under two holds and a sweep** (+328). `hand_ended_gets` 2,214: two
   guards' drops (226), the marked rows' retirement (`retire_marked` 165), the held reply's block
   zeroed and freed (`memset` 92, `give_block` 115), where zenoh-pico's Final takes its lock once,
   calls the program with the held reply and drops the pending query
   (`vendor/zenoh-pico/src/session/query.c` @
   `pen_qry->_callback(&pen_rep->_reply, pen_qry->_arg);`). Holding the reply until the Final is
   the same on both.

### 15.3 Steps

Each step is named by the layer it replaces, and the send's and the holds' are every operation's;
the order and the expected figures are in section 16.3, beside the put's.

## 16. The put after the prepared puts, and the steps of both

### 16.1 Measured basis

The put at `2d6d5e90b9` (pc5, the 12,000 and 2,000 runs), with the host CPU lane's prepared puts
merged, costs W 2,907 and P 2,540 instructions an operation (1.14). By layer:

| layer | W | P | W - P |
|---|---:|---:|---:|
| the door (`op_put` less `publish_filtered`; `op_put` less `_z_write`) | 309 | 637 | -328 |
| the engine's publish (`publish_filtered` less `send_as`; `_z_write` less `_z_send_n_msg`) | 685 | 155 | +530 |
| the message's send (`send_as`; `_z_send_n_msg`) | 1,751 | 1,586 | +165 |

The door is the cheaper on W: zenoh-pico clones and drops the payload's bytes (`z_bytes_clone` 162,
`z_bytes_drop` 195). The encode is the cheaper on W as well (`push_whole` 353 against
`_z_network_message_encode` 618 and `_z_transport_message_encode` 202).

### 16.2 What W does that zenoh-pico does not

1. **The message crosses four bodies before its frame is written** (put, get, every declaration):
   `send_as` 148, `dispatch_network_message_in` 189, `TxRoute::write` 119 and `push_within` 144 of
   their own, 600 a message, each reading again what the message is and where it goes (the
   deferral, the droppable reading, the conduit's priority, the windows, the lean flag, the place's
   terms), before `send_whole` (step 7) writes the frame. zenoh-pico's send has two bodies of its
   own (`_z_send_n_msg` 52, `_z_transport_tx_send_n_msg` 117).
2. **The prepared put is read as a plan of every face** (+530): `put_on_links` 231 of its own
   (the slot's words read and checked, the faces' set rebuilt of them, the key named again),
   `send_prepared` 113 (the send lock tried, the session's closed word, the holder marked) and
   `legs_after_take` 222 (each face of the set walked, its wire found, its actions made), where
   zenoh-pico's `_z_write` makes the message and hands it to its one transport (74 of its own).

### 16.3 Steps, in order of their share

| step | layer | structure | expected |
|---|---|---|---:|
| 8 | send, every operation | a message the session sends whole enters the link's place from the leg: the conduit, its terms and its window read once in the leg's body, with no dispatch, route or push between it and `send_whole` | -450 a frame |
| 9 | every hold | the session keeps one word that moves with any input of its due or its verdicts; a let-go compares that word alone | -300 a get, -100 a put |
| 10 | put's engine | a prepared put keeps the place of the face it goes to where its plan reaches one, and is written through it with no walk of a set | -350 a put |
| 11 | get's issue | the query to the session's faces, the shape every plain `z_get` has, issued by a body of its own; the general body for the rest | -400 a get |
| 12 | get's door | the door writes the request once where the engine reads it | -300 a get |
| 13 | get's handing | the Final ends the get and hands its reply in the hold that read it | -250 a get |
| 14 | read | the link's due kept as a word its timers write, read at a datagram | -150 a get |
| 15 | decode | the response's chain read by a hook made for the response's carriers | -150 a get |

Each step is one commit, measured against the tip before it with `put`, `get` and `declare-qbl`
where it is every operation's and with its own operation otherwise, and reverted where it does not
reduce. The expected figures are of the readings above, not measurements.

### 16.4 Held back for their size: steps 8 and 11

Both are held back, not dropped: each saves instructions by a body of its own beside the general one,
and the bytes it adds meet the size ratchets, which are not raised.

- **Step 8.** The shipped library's `dispatch_network_message_in` is 1,174 bytes, 311 instructions,
  of which a frame runs about 150 (its own 177 to 189 an operation): the statistics, the barrier and
  the deferral are not compiled in that form, and what is left is the gate, the limits, the lock and
  the arguments laid out for `TxRoute::write`. The four bodies are apart on purpose: one copy of the
  dispatch for each kind of message cost 7 KB on a host build (the comment above `as_encoder`'s
  use). The put's send layer is 165 over zenoh-pico's in all (section 16.1), its encode the cheaper.
  Joining the bodies or adding a path that skips them adds bytes for at most that.
- **Step 11.** A body for the plain `z_get` beside `get_on` (582 of its own a get) is a second copy
  of the issue, every reach of it (groups, the router, the session's own queryables) decided again
  for one shape.

Each is taken up again where the size lane leaves room, or where a structure is found that removes the
work from the one body instead of adding a second.

### 16.5 Step 9 as built: one memo of the let-go's inputs

Read on the get at `56ef247d45`: each of a get's five let-goes ran both memos' fast path
(`ports_again_us`, which only a due read anew calls, 0 a get), `left_dues` 49 and
`publish_verdicts` 37 of their own each, two calls with their prologues, two `Option` records of
inputs loaded, compared and kept apart, and the count of the faces' writes and the links' read twice.
A prepared put takes no hold since `2d6d5e90b9`, so the put does not gain by this step.

The design first named a word every writer of an input moves with its own count. Its writers are
the faces' table (`Supervisor`, `wz-runtime-coop`: every `face_mut`, `place_mut` and
`faces_mut`, 155 callers), the session's tables (`wz-session-core`), the ledger, the periodic
jobs and the lost tokens' retractions: to reach one word, each would be handed it at every call,
or keep a pointer into the state that holds it, which a `&mut` of that state forbids, and the
session keeps no heap to share it from. What is built instead reads the inputs where they lie,
all fields of the one state, once:

- `LetGoInputs` is the verdicts' inputs and the due's, one record, kept in `EngineHalf::let_go_at`
  by the let-go that wrote, and compared inline in `CoreGuard::letting_go`; equal, the let-go writes
  nothing, as zenoh-pico's unlock writes nothing.
- Moved, the one out-of-line body publishes at the inputs read (`publish_verdicts_at`, which reads
  nothing again) and writes the due, each behind its own memo as before.
- A write that asks the next let-go to publish clears both memos (`EngineHalf::republish`), and a
  publish under a hold clears the let-go's, so a let-go never skips a publish it was asked for.
- In the tests, a let-go that skips checks that the verdicts stand at its inputs and that the due's
  word holds what a let-go would write now (`check_let_go_skipped`), and a test forgets the
  verdicts' memo alone to show the check fails (`tests::let_go`).

Expected: about 60 a let-go, about 300 a get; the declarations and the open by their holds.

## 17. A declaration the session is told

### 17.1 The cell

The open's line moved by thousands of instructions between runs of one tree: its peer had declared
a subscriber, each opened session was told of it (a key expression, the subscriber and the Final of
the open's Interest), and whether the session read those before it closed was how the host
scheduled the two processes (0.24 to 2.79 Declares an open over six runs, each about 5,300
instructions with the let-go bookkeeping it brings). The two costs are now measured apart
(`scripts/pico-compare.sh`, THE DECLARATIONS): the open's peer declares nothing, and the cell
`declare-recv` has the peer declare 16 or 80 subscribers at the run's instant, each undeclared at
once, then one on `KEY/done` that the operation's publisher waits for; its line is one declaration
and its undeclaration told to the session. Each run's received declarations are counted (on
zenoh-pico the calls of `_z_interest_process_declares` and `_z_interest_process_undeclares`, on W
the calls of `read_declare` less those of the Final's reader) and a run whose count is not the
cell's is not measured. zenoh-pico's figure is not known yet: its open read none of the peer's
declarations in any run.

### 17.2 What W does with each Declare

Read on the open runs of `56ef247d45` (279 Declares in the larger run: a key expression, the
subscriber and the Final, 93 each), per Declare record: the walk's hand of it
(`EventSink::walk_lent`) 2,819 inclusive, of which `DirectSink::declare` 2,117, and its read
(`read_declare`) 378. Of `declare`: the planes' writes (`dispatch_declare_record`) 871, the
hold's let-go 851 and `tell_declaration`'s own and its news the rest.

1. **The hold's let-go after a declaration costs three times an average one.** The read takes the
   session once a record (`Session::live` in `DirectSink::on_record`; the step itself holds
   nothing in the form a host's locks make, `wz_one_lock` off) and lets it go in
   `tell_declaration`: 851 a Declare, against 263 for the average let-go of the same runs
   (1,032,391 over 3,920). A declaration moves what the verdicts are read off
   (`VerdictInputs`: the matching tables' write count), so the let-go runs the whole
   re-derivation of every write filter's verdict (`publish_verdicts`), whatever the declaration's
   key; zenoh-pico calls only the interests whose key the declaration's intersects, after its
   unlock (`vendor/zenoh-pico/src/session/interest.c` @
   `__unsafe_z_get_interest_by_key_and_flags(zn, flags, &key, decl->_interest_id);`).
2. **Two tables and every plane read every Declare.** `dispatch_record_with_local` is called twice
   a record (558 calls for 279), the subscriber plane takes every record
   (`take_declare_of_record`), and the token plane reads each body (`read_token_view`, once a
   record whatever its kind), each matching the body's variant again. zenoh-pico switches on the
   declaration's kind once and calls its one handler (`vendor/zenoh-pico/src/session/rx.c` @
   `return _z_interest_process_declares(zn, decl, peer);`).
3. **A Final is handed as a declaration.** It takes the same hold and the same planes as a
   subscriber, where zenoh-pico hands it to `_z_interest_process_declare_final` alone. In W the
   planes that asked an Interest (the liveliness get and subscriber, the remote declarations'
   completeness) each read it for their own id.

The subscriber's own row (`bind` 588, its key text from the heap 540) and the key expression's
alias (`bind_within` 412) are the work zenoh-pico does too (a key resolved and copied, a
declaration node allocated) and are not read as a difference until the cell measures both.

### 17.3 Steps

| step | layer | structure | expected |
|---|---|---|---:|
| 16 | the let-go after a declaration | a told declaration marks the write filters whose key its key intersects, and the let-go re-derives those rows alone; one that intersects none moves no verdict | -600 a declaration |
| 17 | declarations | a Declare is handed by its kind to the table and the plane that keep that kind, one match, and no other plane reads it | -300 a declaration |
| 18 | interests | a Final is handed by its Interest's id to the plane that asked it, under the hold, and to no other | about -1,500 a Final |

Step 16 and step 9 (one word for the let-go's inputs) both cut the let-go: whichever lands first
takes the part of the other that reads the same bookkeeping, and the second is measured against it.
The let-go's re-derivation is inlined into `publish_verdicts`, so its parts are not read apart in
these files; the first `declare-recv` run sets whether step 16 is worth its figure.
Each is one commit, measured with `opprofile declare-recv,open,none` against the tip before it, and
reverted where it does not reduce; the figures are of the readings above, not measurements, and
the order among them and against section 16.3 is set by the first measured `declare-recv`.

## 18. The put and the declarations told, at `62d52d2721`

### 18.1 Measured basis

pc5, `scripts/pico-compare.sh opprofile`, run `host-20261210T112823-25` on `62d52d2721`: the put
costs W 2,779.9 and P 2,375.0 instructions an operation net of the loop (1.17), a declaration told
to the session (`declare-recv`, a subscriber and its undeclaration, each its own frame) W 6,840.7
and P 4,105.6 (1.67). The run's report holds each arm's twenty largest functions by their own
instructions; the rest of the line (about 1,200 of the put, 3,300 and 1,600 of the declarations)
lies below them and is read from the run's `per-op.tsv` when the first step is measured. By
layer, the twenty of each arm:

| put, layer | W | P | of it |
|---|---:|---:|---|
| the door | 123 | 279 | `publisher_write`; `_z_publisher_put_impl`, `_z_write`, `_z_n_msg_make_push_put`, `_z_svec_copy` |
| the engine's prepared put | 419 | - | `put_on_links` 231, `legs_after_take` 145, `send_prepared` 43 |
| the message's layers to its frame | 646 | 169 | `send_as` 148, `dispatch_network_message_in` 189, `TxRoute::write` 119, `push_within` 148, `send_whole` 42; `_z_send_n_msg` 52, `_z_transport_tx_send_n_msg` 117 |
| the frame's room and hand-over | 360 | 177 | `hand_over` 78, `hand_through` 74, `reserve_clear` 47, `hand_back` 45, `append` 40, `reserved` 38, `wait_for_room_lent` 38; the transmit mutex 107, `_z_link_send_wbuf` 70 |
| the encoding | 140 | 623 | `encode_vle` 64, `memcpy` 76; `_z_wbuf_write_bytes` 188, `_z_wbuf_write` 84, the push's encoders 182, the numbers 106, `memcpy` 63 |
| the heap | - | 99 | `malloc` 45, `_int_free` 54 |

| declaration told, layer | W | P | of it |
|---|---:|---:|---|
| the read of its frame | 1,338 | 400 | `dispatch_datagram` 410, `receive` 366, `walk_records` 104, `read` 104, `admit_head_in_place` 96, `walk_lent` 122, `record` 136; `_z_unicast_handle_frame` 216, `_z_unicast_process_messages` 122, `_z_zbuf_view` 62 |
| the decode | 626 | 803 | `read_declare` 483, `read_vle_inner` 143; the numbers 480, `_z_network_message_decode` 170, `_z_declaration_decode` 78, the key 75 |
| the tables | 1,063 | 728 | `dispatch_declare_record` 244, `declare` 212, `keyexpr_walk` 223, `next_row` 122, `dispatch_record_with_local` 90, `lend_ref` 90, `split_with` 82; the interests' key match 324, `_z_interest_process_declares` 124 and `undeclares` 103, the lookup of the interests 86, `_z_handle_network_message` 91 |
| the let-go | 486 | - | `publish_verdicts_at` 234, `left_dues` 146, `any_declares` 106 |
| the heap and the locks | - | 561 | |

### 18.2 What makes the difference

The put is held by three keepers of the same message, each deciding again what it is and where
it goes: the engine's prepared put, read as a set of faces and walked (`put_on_links`,
`send_prepared`, `legs_after_take`); four bodies of the core between the leg and its frame
(`send_as`, the dispatch, the route's write, the place's push), each reading the message's
conduit, room and terms anew; and the ring, which books a frame that leaves at once as a record a
later reader could find. zenoh-pico builds the message once and writes it to its one buffer under
its one transmit lock. W's encoding is the cheaper by about 480 and its door by about 150; the
three keepers are about 1,400 against pico's 350. A declaration told is read through the general
record path every kind takes (the stream's frame per datagram, the walk, the record's take of the
session), handed to every plane, and the let-go after it re-derives every write filter's verdict
and the session's due because the one count of the faces' writes moved, whatever key the
declaration named; zenoh-pico switches on the declaration's kind once and calls only the
interests whose key the declaration's meets.

### 18.3 Steps

The size register's rows on the same functions (`deploy/size_register.toml`: S3-1a, S3-1b,
S3-1c, S3-2) are this lane's, so each step is the one change that lowers both the instructions and
the bytes; each is measured with `opprofile put,declare-recv,none` and the size gate's cases
against the tip before it, and reverted where neither falls.

| step | structure | register row |
|---|---|---|
| 19 | the leg borrows the put's one record and names the key alone | S3-1a |
| 20 | the decision is the record | S3-1b |
| 21 | a whole frame's send is one body from the leg to the link's ring: the core's entry takes the leg's record, and one keeper holds the frame's room | S3-1c, S3-2 |
| 22 | a prepared put holds the face place its plan reached and is written there, with no walk of a set | |
| 23 | a declaration told marks the write filters whose key its key meets, and the let-go re-derives those alone (step 16) | |
| 24 | a Declare goes by its kind to the one plane that keeps that kind (step 17) | |

Steps 21 and 24 are designed from the `per-op.tsv` of the first measured step; 23 and 24 meet
the declaration path the sessions lane holds and wait for its word.

Step 23 is taken at the grain of the one count: a peer's declaration or undeclaration of a
subscriber or a queryable moves the faces' count of writes (`MatchingRead::written`) only where
its key intersects the key of a write filter of the same plane (`SessionTables::write_filters_meet`,
`Told::moves`), every relation a filter counts the peers by implying intersection. A record no
plane takes as its kind's (a token, a key's declaration, a Final) and the first that tells the peer
answers Interests (`KeyRule::for_peer` changes for all its rows) still move it. Where it moves,
the let-go re-derives every row as before; marking the met rows alone is left until a measured
case holds many filters.
