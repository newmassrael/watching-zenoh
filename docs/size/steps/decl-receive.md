# Receiving a declaration and an undeclaration: the proof table

Status: design, 2026-12-23. Replacement `DRX`; its first step, `DRX-1`, is in section 6.

The cell is what a session pays to take in a peer's declaration or undeclaration. The bar is the
reference's total in each of the five cases: every cell must cost no more than it. zenoh-pico's
total is written beside it as the second bar. `docs/size/steps/rx-session.md` maps the whole
receiving session; this note owns the part of it that depends on the record received.

## 0. Where the figures come from

Instructions are Callgrind's, read by the measuring lane on 2026-12-22 at core `fc4d44604c0`, with
zenoh-pico at 1.10.2. Two sessions run in the deterministic simulator and only the receiving one is
counted. A figure is the difference of two run lengths over the difference of their operations.

- **The two ratios are of two bars.** 1.32 to 1.84 is wz over the reference. 3.10 to 3.40 is wz over
  zenoh-pico in the same run. The target of this note is the first.
- **An operation is one or two records.** decl/pub and undecl/pub are one record: a key's
  declaration, a key's undeclaration. decl/sub, decl/qbl and undecl/sub are two, each in a frame of
  its own: the entity's record and its key's. Read off the counts: zenoh-pico's
  `_z_network_message_decode` costs 94 in the first two cases and 188 in the others.
- **M** is measured, **D** derived from measured figures, **E** an estimate. No figure under
  "target" is measured.

The layers of the measuring lane's table are cut by file or by function name, and one body can fall
in two of them. This note cuts by the call tree instead: a body with all it calls is counted once.

## 1. The cut: the record's half and the wake's

The record's half is what runs because this record is a declaration:

- `DirectSink::walk_lent` with all it calls: the read of the record and its dispatch;
- `publish_verdicts_at` with all it calls. It runs in the let-go as the take of units ends
  (`DirectSink::end_declare` keeps the hold until then), so it is not inside the walk.

The rest is the wake's half: the turn, the wait, the link's read, the frame's head and the harness.

| case | wz (M) | reference (M) | zenoh-pico (M) | record's half (D) | wake's half (D) | zenoh-pico's halves (D) |
|---|---:|---:|---:|---:|---:|---|
| decl/sub | 12,118.5 | 8,238 | 3,853 | 5,230.5 | 6,888 | 2,475 / 1,378 |
| decl/qbl | 11,850 | 9,004 | 3,825 | 4,926 | 6,924 | 2,419 / 1,406 |
| undecl/sub | 11,428 | 7,580 | 3,451 | 4,531 | 6,897 | 2,060 / 1,391 |
| decl/pub | 7,013 | 4,631 | 2,149 | 1,762 | 5,251 | 986 / 1,163 |
| undecl/pub | 6,505 | 3,541 | 1,914 | 1,246 | 5,259 | 751 / 1,163 |

- zenoh-pico's record's half is `_z_unicast_handle_frame` with all it calls.
- In the one-record cases `walk_lent`'s own cost is taken as 130, half of the 260 of two records.
- The cut holds: the wake's half is the same within 36 across the three two-record cases, and
  within 8 across the two one-record cases, whatever the record was.

**In undecl/pub and decl/pub the wake's half alone is over the reference's total.** No change of the
record's half wins those two cells. Section 5 says what the wake's half must come to.

### 1.1 The dispatch layer, split

The table's dispatch layer is 4,650 in decl/sub. By function name it is 3,744, and that figure is
the same in decl/sub, decl/qbl and undecl/sub, so it does not depend on the record.

| case | dispatch layer (M) | the record's (D) | the turn's (D) |
|---|---:|---:|---:|
| decl/sub | 4,650 | 1,176 | 3,474 |
| decl/pub | 3,604 | 649 | 2,955 |

The record's share is `DirectSink::declare`'s own 270 (136 for one record) and the 906 (513) of
engine lines inside bodies the function rule calls tables, decode or frame: `publish_verdicts_at`,
`walk_lent` and what is inlined in `lend_view`. The turn's share is `seat_wait` 939, `pump` 361,
`row_turn` 340, `rows_due_us` 242, `step_reported` 210, `zext_session_step` 200 and smaller bodies.

## 2. zenoh-pico, line by line

With all each body calls, Ir an operation (M):

| stage | where | decl/sub | decl/qbl | undecl/sub | decl/pub | undecl/pub |
|---|---|---:|---:|---:|---:|---:|
| the frame's loop, its own | `_z_unicast_handle_frame` | 216 | 216 | 216 | 108 | 108 |
| the record's read | `vendor/zenoh-pico/src/protocol/codec/network.c` @ `z_result_t _z_network_message_decode(` | 584 | 549 | 602 | 291 | 181 |
| of it, the declaration | `vendor/zenoh-pico/src/protocol/codec/declarations.c` @ `z_result_t _z_declaration_decode(` | 376 | 341 | 394 | 187 | 77 |
| the hand by kind, its own | `vendor/zenoh-pico/src/session/rx.c` @ `static z_result_t _z_handle_declare_inner(` | 93 | 93 | 91 | 47 | 46 |
| a key declared | `vendor/zenoh-pico/src/session/rx.c` @ `return _z_register_resource(zn, &decl->_decl._body._decl_kexpr._keyexpr, decl->_decl._body._decl_kexpr._id,` | 512 | 512 | | 512 | |
| a key undeclared | `vendor/zenoh-pico/src/session/rx.c` @ `_z_unregister_resource(zn, decl->_decl._body._undecl_kexpr._id, peer);` | | | 396 | | 396 |
| an entity declared | `vendor/zenoh-pico/src/session/interest.c` @ `z_result_t _z_interest_process_declares(` | 1,014 | 998 | | | |
| an entity undeclared | `vendor/zenoh-pico/src/session/interest.c` @ `z_result_t _z_interest_process_undeclares(` | | | 712 | | |

What each does:

1. **One switch on the kind.** `_z_handle_declare_inner` hands a key's declaration to
   `_z_register_resource` and returns. No interest and no filter is asked.
2. **A key declared.** Under the mutex: the id looked up, the key composed and copied, a node
   allocated and linked.
3. **An entity declared.** The key resolved and copied (189), the mutex, the entity looked up by id
   and type, a node allocated, the interests walked once by flag and key
   (`_z_keyexpr_forward_intersects`, 208), the mutex let go, each interest met called.
4. **An entity undeclared.** The node found by id, the same one walk of the interests with the
   node's key, the node freed, each interest met called.
5. **A liveliness token** takes `_z_liveliness_process_token_declare` first and then the same body
   as an entity. No case of the cell measures one.
6. **A write filter met** adds or drops one target in its own list
   (`vendor/zenoh-pico/src/net/filtering.c` @ `static void _z_write_filter_callback(`). What the
   other peers declared is not read again.

## 3. wz, beside it

With all each body calls, less what the next row counts (D, from the measured inclusive figures):

| stage | body | decl/sub | decl/qbl | undecl/sub | decl/pub | undecl/pub |
|---|---|---:|---:|---:|---:|---:|
| A the walk | `DirectSink::walk_lent` | 260 | 260 | 260 | 130 | 130 |
| B the record's read | `lend_view::<DeclareView>` and its codec | 1,115.5 | 962 | 1,308 | 574 | 337 |
| C the hand | `DirectSink::declare` | 360 | 360 | 360 | 181 | 181 |
| D the tables | `SlotObserverOf::dispatch_declare_record` | 1,782 | 1,631 | 890 | 666 | 387 |
| E the verdicts | `publish_verdicts_at` | 1,713 | 1,713 | 1,713 | 211 | 211 |
| | sum | 5,230.5 | 4,926 | 4,531 | 1,762 | 1,246 |

**E is the largest difference, and two thirds of its cases have no reason to pay it.** In decl/qbl
a queryable's declaration meets no publisher's filter, and still 1,713 is paid, the same as in
decl/sub. The reason is the key's record. `dispatch_declare_view_with_local`
(`wz-session-core/src/declare/remote.rs`) answers `Told::Elsewhere` for a key's declaration, and
`Told::moves` reads that as a move, so `ControlParts::dispatch_declare_record` marks the faces'
tables written. That one count then has three readers do work:

- the let-go publishes every filter's verdict again (stage E);
- the let-go writes the session's due again (`DueInputs::written`);
- the ledger is owed a service (`Seen::written`), which reads the matching listeners again.

The last two are in the wake's half. The wake's half of decl/pub is 794 more than receive/8's
4,457 (D), and these two readers are a part of it: 695 in undecl/pub, measured with DRX-1 (5).

A key's declaration moves nothing any of them reads:

- a declared row keeps its key's text from when it was declared, so no alias changes it later;
- a put's key is named by the session's own ids (`key_on_link`), never by an id of the peer's, so no
  prepared put stands on an alias;
- what a Declare says beside its body, the Interest it answers, is read apart
  (`RemoteDeclPeer::interest_named`) and still answers `Told::Met` the first time.

**B holds the text check.** `from_utf8` (243.5 in decl/sub, 129 in decl/pub) is called by the
generated read of a wire key (`out/wz-codecs/wireexpr_local.rs`, `wireexpr_nonlocal.rs`). This
answers `rx-session.md`'s rxs-T2. A received key is lent as text, so the check stays; zenoh-pico
makes none. It is work wz keeps, not a target.

**D asks more than one plane.** For a key's record `dispatch_declare_record` binds the alias and
then still runs `declarations_of_record`: the token's plane, the id spaces, the remote table's
match. zenoh-pico returns after the key. For an entity, the key is related with each filter by the
general relation, which stops at the first byte where the two keys part, where neither has a wildcard
(`out/wz-keyexpr-match/keyexpr_relation.rs:28` is the loop, and `:48` returns). So nothing is walked
here that a cheaper body would spare (DRX-3, section 6).

**C builds a token's room for a record that is none.** `DirectSink::declare` makes a `TokenRoom` for
every Declare, and `lend_token` reads the record's kind before `declarations_of_record` reads it again.
An entity's record pays both as a key's does.

## 4. Targets

| stage | decl/sub | decl/qbl | undecl/sub | decl/pub | undecl/pub | by |
|---|---:|---:|---:|---:|---:|---|
| A | 260 | 260 | 260 | 130 | 130 | kept |
| B | 800 | 700 | 950 | 430 | 270 | DRX-4 |
| C | 160 | 160 | 160 | 80 | 80 | DRX-2b |
| D | 1,670 | 1,519 | 778 | 554 | 275 | DRX-2 |
| E | 0 | 0 | 0 | 0 | 0 | DRX-1, measured (5) |
| **sum (E)** | **2,890** | **2,639** | **2,148** | **1,194** | **755** | |
| now (D) | 5,230.5 | 4,926 | 4,531 | 1,762 | 1,246 | |

D is 112 less in each case: each holds one key's record, and DRX-2 ends it at its alias. D keeps what the
alias table's bind or unbind costs, at most 446 and 235 (D), and about 40 around it. C is 80 a record,
whatever the record is but a token: DRX-2b takes the 101 of 5.1 from each of the two.

E is zero because no record of the five cases meets a filter (5). Where a record meets one, every
filter is still judged again; no case of the cell measures that.

## 5. Whether the targets win

DRX-1 was measured on 2026-12-23 (M): `34cf73b5a53` against its base `cd00a9bd7de`, the receiving
session, the harness of section 0. The base reads within 11 of section 1 in every case.

| | decl/sub | decl/qbl | undecl/sub | decl/pub | undecl/pub |
|---|---:|---:|---:|---:|---:|
| reference (M) | 8,238 | 9,004 | 7,580 | 4,631 | 3,541 |
| base (M) | 12,125.5 | 11,857 | 11,435 | 7,002 | 6,494 |
| with DRX-1 (M) | 9,562.5 | 9,291 | 8,865 | 6,095 | 5,588 |
| change (M) | -2,563 | -2,566 | -2,570 | -907 | -906 |
| over the reference | 1.16 | 1.03 | 1.17 | 1.32 | 1.58 |
| of the change, beyond stage E (D) | 850 | 853 | 857 | 696 | 695 |
| record's half now (D) | 3,517.5 | 3,213 | 2,818 | 1,551 | 1,035 |
| wake's half now (D) | 6,045 | 6,078 | 6,047 | 4,544 | 4,553 |

undecl/qbl went from 11,447 to 8,874 against 12,637, and was won before. Put, get and close did not
move, open and recover moved by 34 at most, and the stack's peaks did not move.

Its bytes, `213a87102fc` against the same base (M; the commits after it change no code): nostd +16,
pdef +112, api +48 and ship +80 of flash, RAM +0 in all four. DRX-2, which takes the arm out again, has
the 112 to pay back.

DRX-1 and DRX-2 together, `f23facc4d5d` against `28cedd45878` (M): nostd +16, pdef +64, api +32 and
ship +80, RAM +0 in all four. So DRX-2 is 0, -48, -16 and 0 (D). What is left is in
`dispatch_declare_record` alone.

**Stage E is gone from all five cases, not from three.** decl/sub and undecl/sub fell as much as
decl/qbl, where no filter is met. So the subscriber's record of those cases meets no filter
either: the key's record alone had the filters judged again (5.2).

What is left to come, with the targets of section 4 (E):

| | decl/sub | decl/qbl | undecl/sub | decl/pub | undecl/pub |
|---|---:|---:|---:|---:|---:|
| 1. with DRX-1 and every target of A to D | 8,935 | 8,717 | 8,195 | 5,738 | 5,308 |
| its margin under the reference | -697 | 287 | -615 | -1,107 | -1,767 |
| 2. and one-read 4 and 5 and rxs-L1 (-1,912) | 7,023 | 6,805 | 6,283 | 3,826 | 3,396 |
| its margin under the reference | 1,215 | 2,199 | 1,297 | 805 | 145 |
| the wake's half may cost at most | 5,348 | 6,365 | 5,432 | 3,437 | 2,786 |

A margin over zero is a win.

- **This lane alone wins decl/qbl**, and no other of the five. Without DRX-4 it is 8,979, 25 under:
  too little to call won on estimates.
- Line 2 is the estimate from before IDLE-1. 5.1 replaces it for undecl/pub; the other four cells
  were not counted again.
- -1,912 is `rx-session.md`'s estimate for receive/8: -1,362 of the turn and -550 of the link's
  read. Those are the receiving session's and the link's lanes', and it is not measured. With it and
  DRX-1 alone four cells win: 7,651, 7,379, 6,953 and 4,183. undecl/pub does not.

**Where decl/sub and decl/qbl part.** wz pays 271.5 more for the subscriber (M), and the reference 766
less. Of the 271.5 the read is 153.5, of which the text check is 114.5 at most, the tables are 151, and
the wake's half is 33 the other way (D). The text check is work wz keeps. The 151 is the scan of the
write filters and the relation with one, asked once, and the undeclaration takes the answer the row kept.
Neither is a body to delete. What is left to delete lies in both cases alike: the hand (DRX-2b).

### 5.1 undecl/pub is not proved

| undecl/pub | whose | takes | total | margin |
|---|---|---:|---:|---:|
| with DRX-1 (M) | this lane | | 5,588 | -2,047 |
| IDLE-1, a step that finds nothing ends at one word, at 325 (E) | receiving session | 843 | 4,745 | -1,204 |
| DRX-2 and DRX-2b (E) | this lane | 213 | 4,532 | -991 |
| one-read 4, rxs-L1, rxs-L2 (E) | receiving session, link | 742 | 3,790 | -249 |
| one-read 5, on the step that has work (E) | receiving session | 690 | 3,100 | 441 |

The margin is 12% of the reference. The cell is won though the four estimates together, 2,488, fall
17% short, and lost at 18%. All but DRX-1 is estimated, so it is not written down as won. Three things
the table does not hold:

- The operation holds one step that finds nothing, 1,168 now (M). IDLE-1 is what brings it to 325.
- The link's 742 is taken at what a received sample pays. A declaration reads two units here, not one.
- `rxs-4a-1223` measured 116 more a received sample than main (M). Unless a later step gives that
  back, it comes off the margin.

DRX-4 would take 67 more, and waits for SCE. This lane's 213 is these two:

- **DRX-2, 112.** `dispatch_declare_record` ran the token's plane, the id spaces and the remote
  table's match after the alias was unbound. None has work for a key's record. D goes from 387 to 275.
- **DRX-2b, 101.** `DirectSink::declare` builds a `TokenRoom` (a key's row and the token's news) for
  every Declare, and reads its answer after. A key's record is no token. C goes from 181 to 80.

No other body was found in the record's half. What stays of it is the walk (130), the read (270) and
the unbind (at most 235): 635 with no hand at all, against zenoh-pico's 751 for its whole half.

### 5.2 Which let-go judges the filters

`publish_verdicts_at` has two callers.

- `CoreGuard::let_go_moved`, from the let-go of a hold that moved a part of what the verdicts or the
  due are read off (`let_go_unmoved`). A peer's Declare moves one of them only by
  `MatchingRead::wrote`, which `ControlParts::dispatch_declare_record` calls where `Told::moves`
  answers so: the record met a write filter, was the first of the peer's to answer an Interest, or
  is a Final or a token.
- `Declarations::publish_verdicts`, from a put's own question (`Session::holds_back_in`) and the C
  ABI's `HeldWriteFilter::withdraw_plain`. A received Declare reaches neither.

Traced at `34cf73b5a53` (M): the receiving session calls `publish_verdicts_at` 0 times in every
window of decl/sub and undecl/sub. No copy written in line hides there. `let_go_moved` is never
written in line, so one build has one body of it for one kind of session, and in the same run the
declaring session does call `publish_verdicts_at` from it. So no record of those cases met a filter.

The declaring session calls it twice an operation, for 164 of its own and 205 with what it calls.
Its own declaration moves `declared_epoch` once, so one of the two at most judges anything (D). The
other let-go had only the due to write, and `let_go_moved` asks for the verdicts whichever of the two
moved: the call finds its inputs as they were and returns. One call would do. The way there is
`LG-1` (`let-go-verdicts.md` 6), which has the let-go read one mark for the verdicts and leaves the
due its own memo. A test of the inputs before the call would be the memo's second comparison, which
LG-1 deletes, so it is not a step here.

### 5.3 What closes the replacement: each item, on one base

The replacement is finished when each of these five items costs no more than the reference, not when
their sum does. Read again by the measuring lane at main `8a91d32cad9` (M), which has DRX-1. That main
frees a value in the open's path that it must keep, so the figures are to be read again on a main
that has the repair.

| | decl/sub | decl/qbl | undecl/sub | decl/pub | undecl/pub |
|---|---:|---:|---:|---:|---:|
| wz (M) | 9,625 | 9,326 | 8,919 | 6,149 | 5,642 |
| reference (M) | 8,409 | 9,184 | 7,778 | 4,757 | 3,658 |
| margin now | -1,216 | -142 | -1,141 | -1,392 | -1,984 |
| margin with every target of A to D (E) | -588.5 | 432 | -471 | -1,035 | -1,704 |
| and with the -1,912 of line 2 (E) | 1,323.5 | 2,344 | 1,441 | 877 | 208 |

- An item here is all the session's thread does in it, where sections 1 and 5 take the difference of
  two run lengths. wz reads 35 to 63 more this way and the reference 117 to 198 more, so a figure of
  one is not set against one of the other. The last two rows take what sections 4 and 5 save from the
  figures of this one.
- undecl/pub's reference is 9,154 the first time and 3,658 each time after. The target is 3,658.
- The sixth received item, undecl/qbl, is won: 8,920.5 against 14,529.2.
- **The declaring side loses no item.** The session that declares a subscriber or a queryable is the
  one that receives a publisher, and the other way round, so the losing decl/sub, decl/qbl and
  undecl/sub are received ones. The six declaring items cost 0.38 to 0.76 of the reference.

## 6. Steps

Each deletes the path it replaces, adds no field, and lands on its own.

**DRX-1. A key's declaration and undeclaration mark nothing written.** The remote table's dispatch
answers `Told::Unmoved` for both. Stage E goes from decl/qbl, decl/pub and undecl/pub, and with it
the two readers in the wake's half. Measured (5): -2,563, -2,566 and -2,570 in the two-record cases,
-907 and -906 in the one-record ones.

**DRX-2. A key's record ends at its alias.** It goes to the alias table and returns, as zenoh-pico's
switch does. No declaration plane is handed it, and DRX-1's arm in the remote table goes with its
test. What the record says of the Interest it answers is read before the return. Stage D.

**DRX-2b. A Declare is handed by its kind once.** `DirectSink::declare` makes a `TokenRoom` for a token's
record alone, and any other goes to its own table: `DeclKind::named_by` is not read in `lend_token` and
again in `declarations_of_record`. Stage C. After `rxs-4a-1223`, which changes the same body.

**DRX-3 is withdrawn.** It was to meet the filters by `KeyFacts` instead of the general relation, on the
belief that the relation walks both keys whole. It does not (section 3), and `KeyFacts::of` reads the whole
declared key, which is more. At most 151 was there to take, in decl/sub alone. `rxs-T3` falls with it on
this side.

**DRX-4. The Declare read straight.** `declare` joins `HOT_DECODE_CODECS`. It waits for SCE's
straight read (`dec.md` 8.0), without which the read stands beside the walker and grows the images.
SCE's answer (2026-12-23), not on its main yet:

- a read names its admission as a type, `cursor.read_frame_by(ByDocument, &mut hook, ..)`, and moving
  the pin alone changes nothing;
- a codec that is not named hot shares one body out of line, so `declare` need not join the hot ones;
- one read left by the set keeps both walkers in the image. So every read of an image moves at once, and
  the size is taken in that form.

The GET lane owns the move. This note's part of it is one site, `DeclareView`'s `LentView::lend`
(`network_message/pull.rs`), which every lent Declare is read by. A heap host also decodes the owned
form (`network_message.rs` @ `wz_codecs::declare::DeclareIn::<LentHeap<'_>>::decode(cursor)?`).

**rxs-T1 is withdrawn.** Stage E, which it was to cut, is gone from the five cells (5.2). The walk
stays for a session whose filter a peer's declaration does meet, which no case measures. If a case
comes to measure it: counts would need a column for each face, since a prepared put stands on which
faces a filter reaches. A narrower rule needs none. A declaration or an undeclaration that finds its
own face reaching the filter by another row, before and after, moves neither a verdict nor a put's
legs.

### 6.1 The rows taken over

- **rxs-T1** (`rx-session.md` 4.3) was taken over and is withdrawn above. `LG-2`, which it waited
  for, stays `one-owner-1218`'s. `LG-1` goes to the lane of the let-go's rows, which moves its owner.
- **rxs-T3** (`rx-session.md` 4.3) was to be DRX-3 and is not taken over: its premise is wrong (6). Its row
  is on `rxs-w1-1223` and is its lane's to close.

### 6.2 Order with the other lanes

| lane | branch | what it moves | order |
|---|---|---|---|
| DET, declaration fixes | `decl-fix-1223` | `engine.rs`, `session_tables/told.rs` | no file shared with DRX-1; either first |
| DET, receive steps | `rxs-4a-1223` | `engine.rs`, `engine/direct.rs` | before DRX-2b, which changes `DirectSink::declare` |
| RX | `rx-s2-1223` | `stream_link.rs` | no file shared |

`decl-undeclare-1221`, the branch ONE-decl-body-3 names, is on main. It is the undeclaration of the
session's own entities, not of a peer's.

## 7. What this note does not claim

- No target is measured. DRX-1's saving is (5).
- The split of `publish_verdicts_at`'s 1,303 below its own 410 between the peers' rows and the
  session's own subscribers is not read. Only the 15 largest bodies of each case are in the table.
- The simulator's zenoh-pico is not `scripts/pico-compare.sh`'s.
