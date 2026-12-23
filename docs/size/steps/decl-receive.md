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
4,457 (D), and these two readers are a part of it. How large a part is not measured.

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
general relation, which walks both keys' chunks even where neither holds a wildcard. The answer for
two such keys is in the tree already (`keyexpr_intersects_text_with` over `KeyFacts`).

## 4. Targets

| stage | decl/sub | decl/qbl | undecl/sub | decl/pub | undecl/pub | by |
|---|---:|---:|---:|---:|---:|---|
| A | 260 | 260 | 260 | 130 | 130 | kept |
| B | 800 | 700 | 950 | 430 | 270 | DRX-4 |
| C | 300 | 300 | 300 | 80 | 80 | DRX-2 |
| D | 1,250 | 1,250 | 750 | 490 | 275 | DRX-2, DRX-3 |
| E | 500 | 0 | 500 | 0 | 0 | DRX-1, then rxs-T1 |
| **sum (E)** | **3,110** | **2,510** | **2,760** | **1,130** | **755** | |
| now (D) | 5,230.5 | 4,926 | 4,531 | 1,762 | 1,246 | |

C and D of the one-record cases are a key's record alone, handed by an entry of its own (DRX-2):
D keeps what the alias table's bind or unbind costs, at most 446 and 235 (D), and about 40 around
it. The two-record cases hold one key's record each and would gain the same; it is not counted.

E stays at 500 where a subscriber's record meets a filter: one relation and one word written. It is
zero only where the record meets none.

## 5. Whether the targets win

| | decl/sub | decl/qbl | undecl/sub | decl/pub | undecl/pub |
|---|---:|---:|---:|---:|---:|
| reference | 8,238 | 9,004 | 7,580 | 4,631 | 3,541 |
| 1. this note's targets, the wake's half as it is | 9,998 | 9,434 | 9,657 | 6,381 | 6,014 |
| 2. with one-read 4 and 5 and rxs-L1 (-1,912) | 8,086 | 7,522 | 7,745 | 4,469 | 4,102 |
| 3. and the bookkeeping of section 3 gone (at most -794) | 7,292 | 6,728 | 6,951 | 3,675 | 3,308 |
| the wake's half may cost at most | 5,128 | 6,494 | 4,820 | 3,501 | 2,786 |
| it must drop by at least | 1,760 | 430 | 2,077 | 1,750 | 2,473 |

- **This lane alone wins none of the five cells.**
- With the other lanes' estimates three cells win at line 2: decl/sub, decl/qbl and decl/pub.
- undecl/sub and undecl/pub win only at line 3, and undecl/pub is not proved (5.1).
- -1,912 is `rx-session.md`'s estimate for receive/8: -1,362 of the turn and -550 of the link's
  read. Those are the receiving session's and the link's lanes'.
- -794 is an upper bound read off the one-record cases. For the two-record cases it is an
  assumption: no receive/8 of that session was measured to compare with.

### 5.1 undecl/pub is not proved

Line 3 leaves undecl/pub 233 under the reference. The two cuts it rests on, -1,912 and -794, are
estimates of 2,706 together, so an error of 9% in them is the whole margin.

What was looked for in the record's half, and found:

- `DirectSink::declare` builds a `TokenRoom` (a key's row and the token's news) for every Declare,
  and reads its answer after. A key's record is no token. C goes from 181 to 80 without it (E).
- `dispatch_declare_record` runs the token's plane, the id spaces and the remote table's match after
  the alias is unbound. None has work for a key's record. D's own 152 goes to 40 without them (E).

Both go with DRX-2 and are in the targets of section 4. No other body was found. **The record's half
cannot prove this cell.** What stays is the walk (130), the read (270) and the unbind (at most 235),
635 with no hand at all, and even that would leave a margin of 353 only. zenoh-pico's
own record's half is 751, against the target of 755.

So the margin has to come from the wake's half, which at line 3 is still 2,553 against zenoh-pico's
1,163. Its largest bodies in this case, by their own cost (M): `seat_wait` 726, `row_turn` 340,
`pump` 334, `StreamFlow::receive` 228, `take_input` 217, `step_reported` 210, `zext_session_step`
200, `wait_ready` 176, `rows_due_us` 156. For the cell to win though those two estimates fall 10%
short, the wake's half must be planned at 2,515, 38 under line 3; at 20% short, 2,245, 308 under.

The -794 is the first to settle, since DRX-1 is written and can be measured. Where it lies
is read off the inclusive figures (D): of the 802 undecl/pub's wake costs over receive/8's, 30 are in the link's read, 22 in the
step around `pump`, and 750 in `pump` and `row_turn`, where the let-go and the ledger are.

## 6. Steps

Each deletes the path it replaces, adds no field, and lands on its own.

**DRX-1. A key's declaration and undeclaration mark nothing written.** The remote table's dispatch
answers `Told::Unmoved` for both. Stage E goes from decl/qbl, decl/pub and undecl/pub, and with it
the two readers in the wake's half. In decl/sub and undecl/sub the entity's own record may still
mark, so nothing is claimed there. Estimate: decl/qbl -1,713, decl/pub and undecl/pub -211, and up
to -794 more in each.

**DRX-2. A Declare is handed by its kind once.** The key's record goes to the alias table and
returns, as zenoh-pico's switch does; an entity's goes to its own table. Deletes the second and
third match of the body (`SubscriberPeer::take_declare`'s own test, `DeclKind::named_by` in
`lend_token` and again in `declarations_of_record`), and for a key's record the `TokenRoom` and the
declaration planes. What the record says of the Interest it answers
is read before the match.

**DRX-3. The filters are met by the relation of facts.** `SessionTables::write_filters_meet` asks
`keyexpr_intersects_text_with`, the body the subscribers' match has, and the general walk stays for a
key with a wildcard. This is `rxs-T3`'s subject on the dispatch's side. The two are one step, and
rxs-T3 is where it is filed.

**DRX-4. The Declare read straight.** `declare` joins `HOT_DECODE_CODECS`. It waits for SCE's
straight read (`dec.md` 8.0), without which the read stands beside the walker and grows the images.

**rxs-T1, narrowed.** Its counts would need a column for each face, since a prepared put stands on
which faces a filter reaches. A narrower rule needs none: a declaration or an undeclaration that
finds its own face reaching the filter by another row, before and after, moves neither a verdict nor
a put's legs. It is read off the rows that stand, at one walk of that face's rows. Whether the
measured cell is such a case is the next thing to read, before either form is started.

### 6.1 The rows taken over

- **rxs-T1** (`rx-session.md` 4.3) is this lane's from here. It waits for LG-2
  (`let-go-verdicts.md` 6), and LG-2 for LG-1. Both are `one-owner-1218`'s and not started, and
  LG-1 has an experiment to pass first (`let-go-verdicts.md` 5). The narrowed form above needs
  neither: both judges read a filter's answer through one body, `SessionTables::peers_answer`, so a
  rule for when that answer stands reaches both.
- **rxs-T3** (`rx-session.md` 4.3) is a step of the tables too, and is this note's DRX-3. Its row is
  on `rxs-w1-1223` and is not on main; its owner moves once that branch lands.

### 6.2 Order with the other lanes

| lane | branch | what it moves | order |
|---|---|---|---|
| DET, declaration fixes | `decl-fix-1223` | `engine.rs`, `session_tables/told.rs` | no file shared with DRX-1; either first |
| DET, receive steps | `rxs-w1-1223` | `engine.rs`, `engine/direct.rs` | before DRX-2, which changes `DirectSink::declare` |
| RX | `rx-s2-1223` | `stream_link.rs` | no file shared |
| GET | `gets4-1222` | `session_tables.rs` | before DRX-3 |

`decl-undeclare-1221`, the branch ONE-decl-body-3 names, is on main. It is the undeclaration of the
session's own entities, not of a peer's.

## 7. What this note does not claim

- No target is measured, and DRX-1's saving is not either.
- The split of `publish_verdicts_at`'s 1,303 below its own 410 between the peers' rows and the
  session's own subscribers is not read. Only the 15 largest bodies of each case are in the table.
- The simulator's zenoh-pico is not `scripts/pico-compare.sh`'s.
