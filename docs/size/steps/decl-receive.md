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
| C | 306 | 306 | 306 | 144 | 144 | DRX-2b (5.1) |
| D | 1,670 | 1,519 | 778 | 554 | 275 | DRX-2 |
| E | 0 | 0 | 0 | 0 | 0 | DRX-1, measured (5) |
| **sum (E)** | **3,036** | **2,785** | **2,294** | **1,258** | **819** | |
| now (D) | 5,230.5 | 4,926 | 4,531 | 1,762 | 1,246 | |

D is 112 less in each case: each holds one key's record, and DRX-2 ends it at its alias. D keeps what the
alias table's bind or unbind costs, at most 446 and 235 (D), and about 40 around it. C goes down by 37 for a
key's record and by 17 for an entity's, counted in 5.1. It was written here as 80 a record, by an estimate no
count bore out; what stays of it is the face's lookup, the two calls and the end of the hold. The 20 of the
key's 37 that lies in `dispatch_declare_record` is counted in this row, not in D's.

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

What is left to come is 5.3's table, item by item.

**Where decl/sub and decl/qbl part.** wz pays 271.5 more for the subscriber (M), and the reference 766
less. Of the 271.5 the read is 153.5, of which the text check is 114.5 at most, the tables are 151, and
the wake's half is 33 the other way (D). The text check is work wz keeps. The 151 is the scan of the
write filters and the relation with one, asked once, and the undeclaration takes the answer the row kept.
Neither is a body to delete. What is left to delete lies in both cases alike: the hand (DRX-2b).

### 5.1 DRX-2b, counted before the step

The first estimate, 101 a record, was wrong. The hand's own path was read in the image of `b0f5fe2c608`
(pdef, one thread), instruction by instruction (D). What goes, for a record that is no token:

| what goes | where | a key's record | an entity's |
|---|---|---:|---:|
| the room of a token, written and its answer read | `DirectSink::declare` | 9 | 9 |
| the kind asked before the token is read | `lend_token` | 5 | 5 |
| the places beside the face, copied twice, 40 bytes each | `FaceSets::split_with` | 11 | 11 |
| the session's own key space, lent for a key declared under no id | `SubscriberPeer::take_declare` | 20 (E) | 0 |
| what comes in: the kind read by the sink, the room asked for | | -8 | -8 |
| **together** | | **37** | **17** |

The kind is not handed on to `dispatch_declare_record`. It is one byte of the body, which that function
compares once whatever else it asks, so an argument is one compare more, read in the nostd code of a first
form that had one (D).

By item (E), from what DRX-2 measured. A two-record item holds one of each:

| | decl/sub | decl/qbl | undecl/sub | decl/pub | undecl/pub |
|---|---:|---:|---:|---:|---:|
| records of a key, of an entity | 1, 1 | 1, 1 | 1, 1 | 1, 0 | 1, 0 |
| DRX-2b | -54 | -54 | -54 | -37 | -37 |

- The copies are not a Declare's alone: each record handed to the tables under its face's lookup makes
  them, so what a put or a query receives loses them too.
- A declared key's scope says no space on the wire, so the own space is still lent where the scope is
  an id. The cases declare their keys spelt out.
- IDLE-1 takes nothing of this: it changes the wait and the step, not the hand of a record.

**Its bytes.** DRX-1 and DRX-2 left `dispatch_declare_record` 16, 64, 32 and 80 larger (nostd, pdef, api,
ship). This step is to give that back: the kind asked in `lend_token` and the copies go from the images that
hold a token's plane or a second face. An image with neither, nostd, has only the test of a key's scope to
gain, and no copy to lose.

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
their sum does. Every figure of the rows marked M is the measuring lane's; an item is all the
session's thread does in it. A figure over zero is what wz still pays more.

| | decl/sub | decl/qbl | undecl/sub | decl/pub | undecl/pub |
|---|---:|---:|---:|---:|---:|
| reference (M) | 8,409 | 9,184 | 7,778 | 4,757 | 3,658 |
| main `36bbdf6af4a`, with DRX-2 (M) | 9,505 | 9,206 | 8,808 | 6,045 | 5,541 |
| with rxs-4a and DRX-2b (M, `b08ca365415`) | 9,529 | 9,232 | 8,845 | 6,070 | 5,576 |
| what DRX-5 took (M) | -74 | -74 | -74 | -37 | -37 |
| **with DRX-5 (M, `ebba9e0170a`)** | **9,455** | **9,158** | **8,771** | **6,033** | **5,539** |
| what IDLE-1 took over rxs-4a (M) | -1,113 | -1,113 | -1,113 | -969 | -969 |
| both (D) | 8,342 | 8,045 | 7,658 | 5,064 | 4,570 |
| **over the reference (D)** | **-67** | **-1,139** | **-120** | **+307** | **+912** |
| rxs-L1, the ring straight (E, section 9) | -137 | -137 | -137 | -95 | -95 |
| after it (E) | -204 | -1,276 | -257 | +212 | +817 |
| the receive's wait replaced, one-read 4 and 5 in it (E) | not counted | not counted | not counted | -881 | -881 |
| after it (E) | -204 | -1,276 | -257 | -669 | -64 |
| DRX-4, the Declare read straight (E) | -315 | -262 | -358 | -144 | -67 |
| **at the end (E)** | **-519** | **-1,538** | **-615** | **-813** | **-131** |

- **decl/sub, decl/qbl and undecl/sub are won once IDLE-1 and this branch are on one main (D).** None is
  counted won before that main is measured. Main has since grown by 29 to 35 in these items, which
  decl/sub's 67 has to bear.
- **undecl/pub is lost by 912 then.** The rows still to come are 1,043, every one of them estimated, so their
  sum wins it by 131. It is lost if they come out an eighth short, and is not counted won before.
- **undecl/pub's reference is 3,658, what each time after the first costs.** The first costs it 9,154: a
  matching of declarations put off until then runs inside it. A mean over a run's few holds that once, and
  falls as the run grows. wz pays the same each time.
- **decl/pub is won by the same replacement.** rxs-L1 and DRX-4 come to 239 against 307: without the wait's
  replacement it is not won.
- The replacement's 881 is its own lane's count of what each body is left with, in an item of one record:

| body | now (M, `3477be82033`) | after (E) |
|---|---:|---:|
| `step_asks` | 510 | 300 |
| `row_turn` | 326 | 200 |
| `pump` | 242 | 130 |
| `OnUnit`'s call | 231 | 60 |
| `zext_session_step` | 200 | 170 |
| the closure of `step_reported` | 183 | 130 |
| `walk_read` | 119 | 60 |
| `rows_due_us` | 78 | 0 |
| `take_held` | 62 | 20 |
| sum | 1,951 | 1,070 |

- `look_of` 48, `placed_wait` 44 and the core's guard 40 fall too, by an amount its lane has not read; none
  of it is in the 881. That `rows_due_us` goes whole on the application's own link is to be measured.
- No step names these: `receive` 241, `stream_try_read` 112, `received_meta` 108, `read_direct` 96,
  `zext_transport_received` 58, `now_us` 42, `delivers_here` 40. 9.3 sets them beside the reference.
- An item here reads 35 to 63 more than the difference of two run lengths that sections 1 and 5 take, and
  the reference's 117 to 198 more. A saving moves from one to the other; a total does not.
- That IDLE-1 adds to the steps of this lane is taken, not measured: they change what runs for a record, it
  the step and the wait.
- DRX-2b took 46, 44, 32, 46 and 36 (M) and rxs-4a beside it cost 74 to 76 (M): `seat_wait` 42 to 44 and
  `pump` 32, the bodies IDLE-1 replaces.
- DRX-2b's functions (M): `bind_alias` -39, `lend_ref` -20, `place` -15, `dispatch_declare_record` +25 to +27.
  In the pdef image nothing new is written into the last: `bind_alias` lies in it before the step and after,
  and the whole of it counts 1 less on a declared key and 1 more on an undeclared one (D). So the 39 and
  the 25 may be one body told under two names, which the measured image has yet to say.

**Side by side, by role.** Each function's own instructions, put to one role by its name (D from the measured
runs; wz with IDLE-1 added; the simulator's own left out). They read 45 to 63 under wz's totals above and
117 to 198 under the reference's. zenoh-pico is the simulator's, for reading and not for judging.

| item | side | the link's read | the wait and the turn | the record read | the tables |
|---|---|---:|---:|---:|---:|
| undecl/pub | wz | 1,297 | 2,061 | 539 | 401 |
| | reference, after the first | 889 | 1,048 | 863 | 245 |
| | zenoh-pico | 266 | 427 | 520 | 302 |
| decl/pub | wz | 1,297 | 2,081 | 627 | 787 |
| | reference | 982 | 1,048 | 1,375 | 701 |
| | zenoh-pico | 268 | 427 | 858 | 197 |
| undecl/sub | wz | 1,753 | 2,827 | 1,616 | 1,076 |
| | reference | 1,588 | 2,430 | 2,278 | 473 |
| | zenoh-pico | 392 | 448 | 1,291 | 884 |
| decl/sub | wz | 1,753 | 2,902 | 1,187 | 2,114 |
| | reference | 1,385 | 2,473 | 2,469 | 1,229 |
| | zenoh-pico | 487 | 448 | 1,708 | 749 |

What wz alone does, in an item of one record (M, IDLE-1's image):

- the wait and the turn: `step_asks` 510, `OnUnit`'s call 231, `rows_due_us` 78, `look_of` 48, `placed_wait` 44. A
  step is taken once more after the one that read, and what is due is asked by one body after another;
- the link: `take_into` 79, `RxRing::push` 63 and one block copy. What came is moved twice (section 9).

**Why the two kinds of item lose apart.** By layer, wz less the reference, on the image of section 1 (D, by
function):

| layer | decl/sub | undecl/sub | decl/pub | undecl/pub |
|---|---:|---:|---:|---:|
| the link's read | 1,094 | 865 | 651 | 682 |
| the turn and the dispatch | 84 | 39 | 1,240 | 1,380 |
| the tables and the verdicts | 2,615 | 2,827 | 417 | 776 |
| the rest | 88 | 117 | 74 | 126 |

- **A publisher's item loses in the turn.** It is one record, and wz pays a whole step for it, and one more
  step that finds nothing. The reference's own dispatch grows by about 1,800 from one record to two, and wz's by
  650. So the same turn that loses 1,240 on one record breaks even on two.
- **A subscriber's item loses in the link and the tables.** It reads two units, and its key and its entity each
  went through the tables. DRX-1 and DRX-2 took 1,825 of the tables' part, and the link's part is rxs-L1's.
- **In undecl/pub the record's half is not what is left.** Reading the record costs wz less than the reference in
  all four items. The turn and the wait hold 1,013 of what undecl/pub is over and 1,033 of decl/pub's.
- The sixth received item, undecl/qbl, is won: 8,920.5 against 14,529.2.
- **The declaring side loses no item.** The session that declares a subscriber or a queryable is the
  one that receives a publisher, and the other way round, so the losing decl/sub, decl/qbl and
  undecl/sub are received ones. The six declaring items cost 0.38 to 0.76 of the reference.

### 5.4 What is still there to delete in the record's half

The four bodies of undecl/pub's half, 622 of its own instructions (M): `lend_view` 201,
`dispatch_declare_record` 161, `declare` 133, `walk_lent` 127. Read line by line on a key's undeclaration:
the first in the nostd image of `f5fc51f74d7`, the next two in the pdef image of `b0f5fe2c608` (D). What
the counts do not hold is said in the row.

| what goes | where | its instructions | its bytes | how |
|---|---|---:|---:|---|
| the whole view copied once more after it is read, 168 bytes | `lend_where_read`, by `read_with`'s value | 7, and 30 in the C library's copy (M) | 24 | **DRX-5**: `read_into_with`, which the codec has already |
| the planes asked of a key's record | `dispatch_declare_record` | 101 (M) | in DRX-2 | landed |
| the own key space lent for an undeclared key | `take_declare` | 20 (E) | in DRX-2b | DRX-2b |
| a token's room, its kind asked again, the places beside a face copied twice | `declare`, `split_with` | 25, less 8 that come in | in DRX-2b | DRX-2b |
| the chain hook put on the cursor and taken off, the view's default made and written over | `lend_view` | in DRX-4's 67 | not counted | DRX-4 |

- **DRX-5 is the one deletion this reading found**, 37 a record, so 74 in an item of two (M). It does not wait
  for SCE. DRX-4, withdrawn since (section 6), writes the same read again: whether its 67 held a part of
  these 37 was not counted when it was estimated, so its rows in 5.3 may hold up to 37 a record too much.
- Not a deletion: the face looked up again for each record (`split_mut` 20, and about 13 around it), since
  the lock is let go of between two of them; the row taken out of the sorted column of aliases
  (`place_of_id`, a block move); the release of the alias's text.
- No other body of the four is a second copy of a work done elsewhere. With DRX-5 in, undecl/pub's end
  is 87 under (E): still planned as lost.

### 5.5 The chain's stack

A Declare taken is one of the five chains that write the receive thread's third page
(`listener-face-at-open.md` 8.14): 9,816 B deep where two pages are 8,192, so 1,624 are to go. That
note's frames are of its own release build; the ones below are read off the size images' code, by what
each function takes at its entry with its return address, and tell what a step moves:

| frame, B | `lend_view` of a Declare: nostd | pdef | api | `DirectSink::declare`: pdef | api |
|---|---:|---:|---:|---:|---:|
| main `4b5e47a8740` | 608 | 592 | 592 | 1,168 | 1,184 |
| with DRX-2b and DRX-5 | 480 | 480 | 480 | 1,152 | 1,168 |
| with DRX-6 too (M, `57ad526f25a`) | 480 | 480 | 480 | 896 | 912 |
| with DRX-7's first form too (M, `13ab1cfc0e5`) | 480 | 480 | 480 | 576 | 592 |
| with DRX-7 as it is (M, `9cadd7cd0dd`) | 480 | 480 | 480 | 160 | 160 |

DRX-6 against main `399f0a003b8`, bytes of the images (M): nostd 0, pdef -128, api +96, RAM 0 in each. All of
it is the one body `DirectSink::declare`; no other frame of the chain moved. With DRX-7's first form against the
same main: nostd 0, pdef +32, api +112, RAM 0, so that form alone was +160 in pdef, past its estimate, and +16 in
api.

**DRX-7 as it is, against main `673a74dc849` (M):** nostd 0, pdef +112, api +80, all of it text, RAM 0 in each. The
one body of 1,548 is gone; `lend_token` 627, `hand_token` 245, `hand_peer_token` 227 and `declare_token` 178 stand in
its place beside a `declare` of about 230, and `lend_view` of a Declare holds the choice between them, +200 in api
and +246 in pdef.

**Every Declare is shallower for it, a token's too (M, the same frames in pdef and api).** Down to the end of
`dispatch_declare_record`:

| a Declare of | main | DRX-7 as it is |
|---|---|---|
| anything but a token | `declare` 912, the planes 640: 1,552 | `declare` 160, the planes 640: 800 |
| a token | the same | `declare_token` 336, `declare` 160, the planes 640: 1,136 |

The first form was deeper for a token, 1,216 and 1,232 to the end of `declare`. What a token's reading takes, 480 in
`lend_token`, is left before the planes are entered, and its hands, 208 and 160, stand under `declare_token` alone.

- **What stood twice in `lend_view` was the view**, returned by the codec's read and copied to be handed.
  DRX-5 leaves one, of 168 B.
- **What stands twice in `declare` is a token's key.** `TokenRoom` holds a key for a token that answers a
  get and another in the news of one that does not, each of `MAX_KEYEXPR_BYTES`, and a token is one
  or the other. Every Declare's hand has both on its frame, though only a token's fills one. DRX-6 leaves
  the news's.
- `walk_lent` is the receive lane's to write again, and no step of this note changes it.
- **Read again by unwinding on main `399f0a003b8` (M, that note's run, a subscriber and a queryable declared):**
  `walk_lent` 1,056, `lend_view` 528, `declare` 1,232, which ends 9,312 B deep, its callees not counted. The unwinder
  tells where a function's own frame ends, so each size is read against its caller's.
- **What is left (D, of that note's first frames).** 6,864 B of the 9,816 lie above `walk_lent`, so `walk_lent` and all
  below it have 1,328 B; they take 2,952. DRX-2b, DRX-5 and DRX-6 take about 400 of it (E, off the size
  images), so about 1,220 stay to go.
- **The largest is `walk_lent`**: 1,064 B in that note's build and 256 in the pdef image. At 256 about 420 would
  stay (E): these steps do not bring the chain under by themselves.
- **Above `walk_lent` 352 B more go (E)** with the walk's hand that stood three times in `walk_read`, which is
  the listener's lane's (`AO-rx-stack`). About 870 stay then, and about 60 with `walk_lent` at 256.
- `dispatch_declare_record`, 624 B in the pdef image, holds a key's room too, 264 B: where a key named by an
  alias and a suffix is composed (`remote.rs`'s `composed`) before the row's block is made and it is copied in.
- **The slots of that build's code (M, by the source line that writes each; before these steps):**

  | body | its frame | what stands there and is no part of a Declare that names no token |
  |---|---:|---|
  | `walk_lent` | 1,064 | the hand of a repeated Push, inlined from `push/repeats.rs` and the ABI's callbacks: about 660 |
  | `DirectSink::declare` | 1,208 | the token's room, 560, and the answer a token is handed to a get as, about 200 |
  | `lend_view` of a Declare | 616 | the second view, taken by DRX-5 |

- **So DRX-7 gives a token's Declare a frame of its own.** `declare` was to be about 450 after it (E: 1,208 less 560
  and 200); the size images read 160.
- **The hand of a repeated Push is the receive lane's**, whose walk it is in. Out of line it leaves `walk_lent`
  about 400 (E), and costs a repeated Push a call.
- What the chain comes to, over two pages (E: 6,512 above it, then `walk_lent`, `lend_view` 504, `declare` 450):

  | a Declare of | below `declare` | with `walk_lent` 1,064 | with it 400 |
  |---|---:|---:|---:|
  | a Final, which the chain above was read of | 64 | +402 | **-262** |
  | a subscriber or a queryable, through the plane's `dispatch_declare_record` | 624 and its callees | +962 | +298 |

- **A plane's Declare is deeper than the chain that was read**, which had none come in. Under two pages it
  needs about 300 more, of `dispatch_declare_record`'s 624 or of what lies above the walk.
- **The first of it to look at is the room a key is composed in, 264 (D).** The data path composes in its policy's
  room; a declaration composes in the session's one room, which its observer keeps (5.7).
- The page comes back only with the other four chains, so no step here is counted as RAM.

### 5.6 The same frames where one thread does it all

In the build of one thread, session 1's peak in the reference is 2,952 B. The stage of a declare and of a
recover is 4,232 B deep on main `23e56125455` (M, the measuring lane's chain), and 2,400 of it are three
bodies of this row, so the other 1,832 are not this row's. **More than 1,280 B are to go**, or the three may
hold less than 1,120. This is a condition of the row's end beside the instructions.

| body | its frame (M) | why it is large (D, by the line that writes each slot, 5.5) | what goes (E) |
|---|---:|---|---:|
| `DirectSink::declare` | 1,216 | a token's room, with the text of its key twice, and the hand of a token are made here for every Declare | 256 by DRX-6; about 500 more with neither room nor hand here |
| `dispatch_declare_record` | 704 | a key named by an alias and a suffix is composed here, and then copied into its row | 264 |
| `lend_view` of a Declare | 480 | the view the codec reads, 168 B, is made here and lent; its second copy went with DRX-5 | not read past the view |

- **What is named comes to about 1,020 and is short by about 260.** The rest is to be found in what
  `lend_view` holds beside the view and in the 440 of `dispatch_declare_record` that are no key.
- All three are the one fault: a value is made in the frame of a body every Declare passes, for the few that
  use it, or on its way to the place it is kept in.

### 5.7 The room a key is composed in, lent by its type

A key named by an alias and a suffix is composed before it is matched or kept. The frame of
`dispatch_declare_record` had 264 B for it under every Declare, and the pooled forms had a session's room
beside it: a cell with a mark, read through a pointer, that a hold marked and unmarked as it went.

**The room is now the last field of the session's observer**, `room: P::Compose`, of the type its policy names:

| the policy's room | what it is | the frame beside it |
|---|---|---|
| a composed row (`ComposeInline`) | the session's one place | `NoFrame`, of no bytes |
| `ComposeInFrame`, of no bytes | none | a `KeyexprBuf`, as before |

`ComposeRoom::buffer` borrows both by `&mut` and answers the `KeyexprOut` a key is composed in. So a second
composition in one record does not compile, and the mark, its debug assertion and the pointer are deleted. It
is last, so no field a Push reads moves.

**Do two reading threads want it at once? No.** Twelve bodies resolve a key in the many-thread library (M,
`cbb475cae40`). Three took the session's room: a key's declaration under an alias, `read_link_interest` and
`read_link_interest_once`. All three run under the session's hold with the tables by `&mut`. A Push composes in the row
of the frame that reads it, a Request in `keep_request`'s and a Reply in `hand_reply`'s.

**What taking the room cost** (counted off the machine code of `3d42cc1a496`, not off a run):

| the path | took it | instructions |
|---|---|---:|
| a Push | no; it made an empty hold and looked at it as it left | 4 |
| a key declared under an alias | yes | about 7 |
| an Interest | yes | about 7 |
| an entity's Declare | no; it had its own `KeyexprBuf` | 0 |

The mark is neither read nor written now, and no hold is made or let go. A run of it is not measured yet. Two more
things go in the same step:

- A token was looked up among the gets once to choose its place and again to be admitted, by two bodies. One
  body admits it at the place the lookup answered, so `admit_own_token` and `admit_routed_token` are one.
- A Declare was read under a hold that was then moved to where the read keeps it. It is read where the hold is
  taken to: 7 fewer for a Declare (counted off the code).

**The frames** (M, the size images of `c770730130f` over main `377c806f10f`; pdef and api read the same):

| body | before | after |
|---|---:|---:|
| `dispatch_declare_record` | 640 | **432** |
| the same where every row stands in the image | 528 | **272** |
| `DirectSink::declare` | 160 | 192 |
| `DirectSink::declare_token` | 336 | 368 |
| `lend_view` of a Declare | 480 | 480 |
| down to the end of a Declare's planes | 1,280 | **1,104** |
| the same for a token's | 1,616 | **1,472** |

- `declare` and `declare_token` hold 32 more each: the hold is kept where it was taken.
- **The three images** (M): pdef -560 B and api -416 of text, so the 112 and 80 of DRX-7 are paid back; static
  RAM 0 in each.
- **The image of static rows alone is 16 B of text more**, all of it where the next body starts. `lend_view` has the
  same 686 instructions and is 2 B more: the compiler took `r12` for a base in place of `r15`, a byte longer to write in
  each of two. `dispatch_declare_record` is 2 B less and has 301 instructions for 299: the room's address is made at its
  start for every record, and kept over two of its calls, where the places it stood in the frame were made as needed.

**Can `hand_token` and `hand_peer_token` be one?** Not to a gain. They share what every body ends with and nothing
else, and `hand_peer_token` has a second caller, the let-go of a lost link's tokens. One body would save about 20 B
(E). What was written twice between them was a lookup and a copy of the snapshot's claim, and those are deleted.

## 6. Steps

Each deletes the path it replaces, adds no field, and lands on its own.

**DRX-1. A key's declaration and undeclaration mark nothing written.** The remote table's dispatch
answers `Told::Unmoved` for both. Stage E goes from decl/qbl, decl/pub and undecl/pub, and with it
the two readers in the wake's half. Measured (5): -2,563, -2,566 and -2,570 in the two-record cases,
-907 and -906 in the one-record ones.

**DRX-2. A key's record ends at its alias.** It goes to the alias table and returns, as zenoh-pico's
switch does. No declaration plane is handed it, and DRX-1's arm in the remote table goes with its
test. What the record says of the Interest it answers is read before the return. Stage D.

**DRX-2b. A token's room for a token's record alone.** `DirectSink::declare` reads the kind and makes a
`TokenRoom` for a token's record alone, and `lend_token` is called for such a one alone. The places
beside a face are read where its lookup answers them, and the session's own key space is lent for a key
declared under an id alone. Stage C. Over `rxs-4a-1223`, which changes the same body. Measured (5.3): -46,
-44, -32, -46 and -36.

**DRX-5. A record's view read where it is handed from.** `lend_where_read` makes the view's default and has
the codec's `read_into_with` read into it, in place of `read_with`, which returns the view by value. The
copy of the whole view goes, of a Declare, an Oam and a ResponseFinal. An Interest's was returned with no copy,
so its read stays the one that returns it. Stage B. Measured (5.3): -37 a record.

**DRX-6. A peer token's key held once.** `TokenRoom` loses its own key, and the get's claim writes the
news's (5.5). Judged on the frame of `DirectSink::declare`; no instruction is counted.

**DRX-7. A token's Declare in its own frame.** `declare` holds no room and no hand: one body for every
Declare. A token's record is read through it by `declare_token`, which gives the room, keeps the hold, and
hands the token with the dispatch's frame gone (5.5). `lend_token`, `hand_token` and `hand_peer_token` are bodies
out of line, so their places stand under no other Declare. `SplitWith` goes first, in a commit of its own
(8). Judged on the frame of `DirectSink::declare`, and on no Declare of another kind costing an instruction
more. A token's makes one call more.

**DRX-8. A declaration's key composed in the session's one room.** The room is a field of the session's
observer, of its policy's type, and is lent for one record by `&mut`. The 264 B leave the frame of
`dispatch_declare_record`, and the mark that kept a second hold out is deleted with the pointer it was read
through (5.7). A token's get is looked up once, and a Declare is read in the place its hold is taken to.
Judged on the frames of the chain, with no Push and no Declare costing an instruction more.

**DRX-9. A token and its key told in one frame, and leaving no mark.** Its table is section 10, what is built
10.7 and what is left 10.8. The two messages stay two, as zenoh-pico's, and leave together. A declaration sent
is not won by what is built (E).

**DRX-3 is withdrawn.** It was to meet the filters by `KeyFacts` instead of the general relation, on the
belief that the relation walks both keys whole. It does not (section 3), and `KeyFacts::of` reads the whole
declared key, which is more. At most 151 was there to take, in decl/sub alone. `rxs-T3` falls with it on
this side.

**DRX-4 is withdrawn (2026-12-25).** Three things were to come of it, and none is left to it. The five items a session
receives, which it was a part of winning, are won without it (section 12, M). The body it named for deletion,
`SubscriberPeer::take_declare`'s match, went with DRX-2b. And no cell still lost is won by it: its estimate was 67 to 358 an
item (E), and the received cells still lost are over by 371 and more (M, 13.4). SCE's straight read comes, if it comes,
with the move of SCE's pin and is judged there. What it was, for that day:

**The Declare read straight.** `declare` joins `HOT_DECODE_CODECS`. It waits for SCE's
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

## 8. The one-thread chain, by what holds each byte

5.6 was read on an older main. This is the same chain on `3d42cc1a496`, and what DRX-7 and DRX-8 take of it.

In the one-thread library the first session's deepest call is this chain in three of the measured phases: a
peer's declarations read, the same read again over a new link, and the entities declared after that. It is
4,072 B in each (M, main `3d42cc1a496`, before DRX-6). The reference is 3,224 in the first two, so 848 were to go.
The frames, from the read down, for a subscriber's declaration:

| frame | B (M) | whose |
|---|---:|---|
| `Session::walk_read`, `RowRx::take_held`, `StreamFlow::receive`, `OnUnit`'s call | 128, 192, 320, 368 | the link's read |
| `walk_lent`, `lend_view` of a Declare | 240, 480 | the receive lane |
| **`DirectSink::declare`** | **1,232** | this note |
| **`SlotObserverOf::dispatch_declare_record`** | **704** | this note |
| `RemoteDeclPeer::bind` and what is under it | 408 | not looked at |

Read off that library's code, each slot by the source that writes it (D; the sums are the frames):

| `DirectSink::declare` | B | written for |
|---|---:|---|
| the token's room: two key texts; DRX-6 left one, so about 256 less on main (E) | 560 | a token |
| the reply a token answers a get as, or the news a subscriber is told, and that call's own places | 280 | a token |
| the key spaces a token's key is read through, that key resolved, the rows lent for both | 144 | a token |
| the face's split, the sets beside it, the snapshot's claim, the drop of a stale snapshot leg | 96 | any |
| the saved values of the body | 96 | any |
| the registers saved, the return address | 56 | any |

| `dispatch_declare_record` | B | written for |
|---|---:|---|
| the room a key is composed in; a queryable's extension and a token's spaces lie over it | 264 | a key of an alias and a suffix, or of an id of the session's own |
| the key spaces, laid from the values below | 80 | an entity |
| the values the key spaces are laid from, kept apart from them, 8 of them padding | 64 | an entity |
| what the filters and the verdicts are asked through, the rows lent under an alias | 72 | any |
| a queryable's extension as it is read | 40 | a queryable |
| the resolved key | 24 | any |
| the saved values of the body | 88 | any |
| the registers saved, the return address, two arguments pushed for `bind` | 72 | any |

- **984 of `declare`'s 1,232 are written for a token alone.** With DRX-6, on `cbb475cae40`, `declare` is 960 (M) in
  the one-thread and the many-thread library alike, so 712 of them are a token's; `dispatch_declare_record` is 16
  more than here (M).
- **264 of `dispatch_declare_record`'s 704 are written for a composed key alone.** Whether a declaration of these
  phases composes one is not read yet.

**Whether it wins (E).** 4,072 less the 272 of DRX-6 and with those 16 is 3,816. DRX-7 takes the token's 712 and
gives back at most 32 of saved values: about 3,136, which is 88 under. DRX-8 takes up to 264 more. The phase
then ends at its next deepest call, which no table names yet.

**With the frames of DRX-7 as it is (E, the size images' laid on that chain):** `declare` is 752 less, so about
3,064 for a subscriber's or a queryable's, 160 under. A token's stands on `declare_token` too, 416 less than main:
about 3,400, 176 over until DRX-8 takes its 264.

**With DRX-7 landed (M, the measuring lane):** the one-thread chain is 3,816 to 3,032 where
declarations are read and 3,672 to 2,888 where they are read again, so both are under the reference's 3,224. The other
two phases did not move, 4,536 where the entities are declared and 3,960 where they are said again: their deepest
calls are the sender's, under `write_face` and `send_change`, and no step of this note is in them.
A token's own chain is not measured. With DRX-8 the two read phases are
176 less again (E), by the frames of 5.7.

**The declaring thread of the many-thread library** stands on the same two bodies: its chain is 9,576 B deep, 8,336 to
the end of `declare`, itself 992 there (M, `b8bb984f012`), where two pages are 8,192. With DRX-7 and DRX-8 it is
about 440 over (E), and that is the read's above them.

**Why DRX-7's first form was held.** It cost every Declare 81 instructions (M). Of a publisher's four, for each record
(M): `FaceSets::split_with` +32, its callback +36, `dispatch_declare_record` +47, `lend_view` +5, `declare` -37.
What stood between the face's lookup and its planes had been written into `declare`, and became bodies of their
own:

| what stood there | why | now |
|---|---|---|
| `split_with` | tells a place that holds another face, and lends the sets beside | kept, written into `with_face`, its one caller |
| `SplitWith`, a function pointer over a closure | one body for the closure, by a type of its own | deleted: the closure has one caller, and the pointer kept it apart |
| the Declare's closure | lends the token, then hands the planes the record | kept, written into the split |

## 9. The link's bytes: rxs-L1

The row is taken over from `rx-session.md` 3.3. Its code waits for IDLE-1 on main.

### 9.1 The two moves, and which links make them

| link | first move | second move |
|---|---|---|
| a stream of the program's transport | the program's bytes into the link's ring, in the program's call | the ring into the link's stream buffer, in the session's receive |
| a datagram of it | the same, with a head and a locator before it | the ring into the link's buffer |
| a stream over a socket | none: what came waits in the stack | the stack into the stream buffer |
| a secure channel, over a socket | the stack into the channel's own buffer | its plain bytes into the stream buffer |

- **Why the first.** The program's buffer is its own again once its call returns, and the call may come from
  another thread, or from inside a callback, while a batch of the link's buffer is lent.
- **Why the second.** The framing reads a batch where it lies whole, and the ring may cut it at its end.
- **Only the program's transport has the ring.** It carries no secure channel (`app_link.rs`'s `kind_at`
  refuses a `tls/` locator), and a socket's receive runs neither move of it. So this step is no part of a
  receive over a socket, and is counted in no row of one.

What they cost (M, `3477be82033`, a call with all it calls):

| | one record | two records |
|---|---:|---:|
| `RxRing::push`, of it the block copy | 91, 28 | 174 to 180, 54 |
| `RxRing::take_into`, of it the block copy | 107, 28 | 103 to 104, 24 |

A two-record item is handed in twice and read once, so the second move is not paid twice. Each move makes
two block copies, one to the ring's end and one from its front, and the second is empty.

### 9.2 Four forms, and the ring straight

| form | saves, one record (E) | a batch cut at the ring's end | why not |
|---|---:|---|---|
| the read posted, as a completion port's is (`read_posted`) | 0 | cannot be | the receive runs once an item and lends (M): none runs after it to post the next read |
| the batch lent where the ring holds it | 107, less a hold of the table | copied out, a second way to read | the lent batch keeps its room in the queue, so a chunk within the bound is refused where an empty queue took it; given back at the lend's end it costs a hold more |
| the bytes written behind what the stream buffer holds | about 125 | goes to the ring, as today | the ring stays for what does not fit, so nothing is deleted; 12 bytes of RAM a link; the receive must rewind this link's buffer by another rule |
| **the ring straight**: the bytes that do not reach its end go in one copy and out in one | **about 95** | both runs, as today, in a body out of the way | |

- The straight ring keeps the two moves and makes each one block copy. An empty ring starts at its front
  (`RxRing::consume`), so what comes to a quiet link never reaches the end.
- It is 63 to about 35 and 79 to about 40 of the bodies' own, and an empty block copy of 14 each: 95 in an item
  of one record, 137 in one of two, which pushes twice.
- One body serves both kinds of link, and a datagram gains most: it is queued in three pieces.
- **The one copy itself is worth about 30 more**, for one form's RAM and a rule of its own. At 1,024 bytes the
  second copy is worth more, and no case of the five reads that much. It is not taken.
- **rxs-L1 is this form, a diet** (decided 2026-12-24): no image grows, and no RAM.

### 9.3 What no step touches, beside the reference

undecl/pub, own instructions (M), the simulator's own left out on both sides:

| place | wz | reference |
|---|---:|---:|
| the bytes handed in, without the ring's move | `received_meta` 108, `zext_transport_received` 58, `Link::push` 37, `admit` 31, `wake` 23: **257** | none: they wait in its stack |
| the read of the link | `stream_try_read` 112 | 56 |
| the framing | `receive` 241 | 439 |
| the turn of the read | `read_direct` 96 | 120 |
| the clock | `now_us` 42 | 34 |
| whether this thread delivers | `delivers_here` 40 | 54 |

- **The framing, the turn and the delivery already cost less than the reference's.** Nothing is looked for there.
- **The next candidate is the hand-in, 257.** It is the largest of what wz alone does here. The call builds a
  datagram's facts for a stream, asks the link's kind once for each rule of the other kinds, and finds the
  bound in `admit` and again in the ring. A stream met once by its kind is about 160 (E), so about 95 an item
  of one record and twice that in one of two.
- It is row rxs-L3 (9.4). It would take undecl/pub's margin from 131 to about 226 (E), which is still not
  counted won.
- It is the program's transport's alone: over a socket it saves nothing. There `stream_try_read`'s 112 is the
  line over the reference, and it holds the table of this transport, so a socket's has to be read apart.

### 9.4 rxs-L3: a stream is not asked a datagram's rules

A link's kind is fixed where it is opened (`Link::reset`) and does not move after. The hand-in reads it once
and goes one way:

| rule | asked now of a stream | after |
|---|---|---|
| a listener carries nothing | yes | by the one match on the kind |
| a group's missing fact, its destination | twice, by the kind | in a datagram's arm |
| a group's source | once more, after the state | in a datagram's arm |
| no bytes, of a stream | by the kind | in a stream's arm |
| the longest datagram and locator | by the kind | in a datagram's arm |
| what a record takes in the ring (`stored_len`) | by the kind | in a datagram's arm: a stream's is its length |
| the head and the locator pushed before the bytes (`Link::push`) | by the kind | in a datagram's arm |
| the state, the bound, the mark | yes | yes, one body for both |

- The order of the refusals is kept: a program is answered as now for every kind and state.
- 257 to about 160 (E), so about 95 an item of one record and twice that in one of two. No field is added.
- A diet, after rxs-L1, which writes the ring's half of the same call. Both wait for IDLE-1 on main.

## 10. A token's declaration: DRX-9

Status: being built, 2026-12-25. Sections 10.1 to 10.4 are the table it was planned by, of the one-message
form; 10.6 and on are the cells as measured since, in both forms, and what is built. The default stays
zenoh-pico's two messages, and the cells are compared in both forms side by side.

A liveliness token is told in two messages, its key's declaration and its own, and taken back in two. The
reference sends one and one, the key written out. zenoh-pico sends two and two, as wz does. One thread, main
`a7f89afbc80` (M):

| cell | reference | wz | over |
|---|---:|---:|---:|
| declare, the session that receives | 7,906 | 10,644 | +2,738 |
| declare, the session that declares | 7,127 | 12,878 | +5,751 |
| undeclare, the session that receives | 7,201 | 10,038 | +2,837 |
| undeclare, the session that declares | 7,456 | 10,514 | +3,058 |

### 10.1 Function by function

wz's own instructions, the 25 largest of each cell (M); they are 52% to 58% of it, and the rest is not listed. **The
reference's and zenoh-pico's functions are not measured for these cells**, so no line below is set beside one of
theirs. "2nd" marks what is there for the second message; "wz" what a token's one message would still pay that
nothing reads.

**The session that receives** (declare, undeclare):

| function | declare | undeclare | |
|---|---:|---:|---|
| `seat_wait`, `pump`, `wait_ready`, `to_front`, `pending` | 1,377 | 1,377 | the turn; how much is 2nd is not read |
| `OnUnit`'s call | 425 | 425 | half 2nd |
| `lend_view` | 399 | 395 | half 2nd |
| `DirectSink::declare` | 327 | 325 | half 2nd |
| `row_turn`, `session_turn` | 449 | 449 | `row_turn` half 2nd |
| `receive` | 310 | 310 | |
| `dispatch_declare_record` | 287 | 194 | half 2nd |
| `received_meta`, `walk_lent` | 414 | 414 | half 2nd |
| `write_verdicts_at`, `let_go_moved`, `retracting` | 639 | 639 | **wz** (10.2) |
| `keyexpr_walk`, `relate`, `keyexpr_chunk_relate` | 650 | 650 | the token met with the program's subscriber |
| `KeySpace::kept`, `resolve_rows`, `bind_place` | 473 | under 112 each | the key's row in part, 2nd |

**The session that declares**:

| function | declare | undeclare | |
|---|---:|---:|---|
| `seat_wait`, `pump`, `wait_ready`, `session_turn` | 1,329 | 1,329 | the turn |
| `next_untold`, `SpanCols::next` | 1,105 | - | most of it 2nd: the walk starts at the key's row and goes through every kind's table to the token's |
| `first_retraction`, `first_bit_from` | - | 704 | half 2nd (E) |
| `dispatch_network_message_in` | 422 | 422 | half 2nd |
| `send_once`, `RingLend::lend`, `push_within`, `hand_over`, `lay`, `push`, `write_message` | 1,702 | 1,703 | half 2nd |
| `write_face` | 316 | 338 | |
| `say_declared` | 192 | - | half 2nd |
| `owe_retraction`, `hold_told_slot`, `send_change` | - | 443 | half 2nd |
| `declare_keyexpr_on` | 137 | - | 2nd |
| `declare`, `admit`, `decided_apart`, `declare_stated` | 747 | - | |
| `canon_status` | 230 | - | the key's form |
| `undeclare`, `undo`, `undeclare_row_as` | - | 629 | |

### 10.2 What would go

1. **The key's message.** `EntityKeyDeclaration::rule` alone decides it. Under the policy's value `zenoh` a token
   already declares no key and is announced on the caller's, by its id where the caller declared it and written
   out where not. So no new body is written, and none is deleted either: the whole key's declaration stays for a
   liveliness subscriber.
2. **The mark a token leaves.** The declaration planes answer a token's record `Told::Elsewhere`, which reads as a
   move, so `dispatch_declare_record` marks the peers' tables written and the let-go after it reads the due and
   writes every verdict again. What reads that mark is the filters' verdicts, the put's plans, the matching
   listeners and the due, and no one of them reads a token: a lost link's tokens move a count of their own
   (`retractions_moved`). DRX-1 took the same from a key's record. A Final keeps its mark, and so does the first
   record that shows the peer answers Interests.

The receivers of zenoh and of zenoh-pico take a token and its undeclaration with the key written out (read in
their sources at 1.10.2, not run).

### 10.3 Whether they win

What a second message costs is read off cells that differ by one, at `72740394ec0`, a main before the tokens'
(M, their difference D): received, decl/sub 7,779 less decl/pub 4,654 is 3,124, and 7,151 less 4,173 is 2,978; sent,
undecl/sub 10,941 less undecl/pub 8,246 is 2,695. The kinds differ too, so that a token's costs the same is an
estimate. No pair of cells differs by one message in a declaration sent. It is summed from 10.1: half of a
message's lines, 1,158; 885 of the walk's; the key's 137, and 50 of `KeySpace::kept`; and 930 for the callees not
listed, in the share an undeclaration sent shows. That is 3,160 (E).

| cell | wz (M) | the key's message (E) | after | reference (M) | over | the mark (E) |
|---|---:|---:|---:|---:|---:|---:|
| declare, received | 10,644 | -3,124 | 7,520 | 7,906 | **-386** | -500 to -639 |
| undeclare, received | 10,038 | -2,978 | 7,060 | 7,201 | **-141** | -500 to -639 |
| undeclare, sent | 10,514 | -2,695 | 7,819 | 7,456 | **+363** | none |
| declare, sent | 12,878 | -3,160 | 9,718 | 7,127 | **+2,591** | none |

- **The two received cells win** by the message alone, narrowly, and with the mark by 641 to 1,025.
- **The two sent cells do not.** Nothing read here holds 2,591. Which of our lines the reference does not have is
  not to be told without its functions, so the step does not start until they are measured.
- The message can be measured before any code: a session that states `entity-key-declaration = zenoh` tells a token
  so today. It moves the first column of estimates to M.

### 10.4 What is to be decided first

- **The default's meaning.** `zenoh-pico`, the default, is zenoh-pico's own wire, which declares a token's key. To
  send one message by default either that value stops being its library's, or the default moves to `zenoh`, which
  moves how a subscriber is announced too, or the cells are compared under `zenoh`, the form the reference has.
- **A key declared by the session and handed as text** is written out. To name it by its id costs a search of
  the keys at each declaration, and zenoh does not look either.

### 10.5 What the step owes

DRX-8 left the image of static rows 16 B larger, and one instruction more for every Declare there: the room's
address, made at the dispatch's start. DRX-9 pays both back.

### 10.6 The four cells in both forms

At main `377c806f10f` (M), before any of 10.7. "One message" is a session opened with
`entity-key-declaration = zenoh`. zenoh-pico sends two messages and is measured with threads alone.

| cell | threads | reference | zenoh-pico | wz, two messages | wz, one message |
|---|---|---:|---:|---:|---:|
| declare, received | many | 6,435 | 6,391 | 10,673 | 8,415 |
| declare, sent | many | 8,439 | 6,532 | 13,805 | 9,969 |
| undeclare, received | many | 5,731 | 5,138 | 10,128 | 8,471 |
| undeclare, sent | many | 9,047 | 5,151 | 11,490 | 8,728 |
| declare, received | one | 7,790 | - | 10,028 | 7,782 |
| declare, sent | one | 7,127 | - | 12,768 | 8,957 |
| undeclare, received | one | 7,085 | - | 9,416 | 7,838 |
| undeclare, sent | one | 7,456 | - | 10,410 | 7,632 |

zenoh-pico wins all four with two messages, so the number of messages is not the whole of what wz pays: the
rest is work wz's own path does. A watcher is told alike, its key's declaration and then its Interest. Measured
over the reference: 20,357 against 11,332 to begin one and 12,557 against 9,437 to end it, on the session that
asks; 5,471 against 3,787 and 4,791 against 4,073 on the one that is asked.

### 10.7 What is built

Each is one commit or a few, and each deletes what it replaces. No step below has been measured by a run yet; the
instructions named are estimates of the lines of 10.6's tables by function that no longer run.

1. **A token marks nothing.** The second of 10.2, on the session that receives. A Declare's record answers
   whether it moved what a verdict reads, and a key's own Declare is taken apart from the others.
2. **The verdicts' count moves for the rows a verdict reads.** On the session that declares. A token's row, a
   key's and a liveliness subscriber's moved the count the filters' verdicts are kept by, so each was followed by a
   verdict written again, 1,633 (M), and by every kept put prepared again. A subscriber's row and a queryable's move
   it now, and no other.
3. **The telling counts no move of the links.** The walk that tells a face what it is owed reached the face by the
   door that counts a move of the links, so the step after any declaration of the session's own ran a whole turn:
   about 2,300 (E). A move is counted where the links did move, and where a declaration was not told whole.
4. **A key's message leaves in the frame of the one made on it.** Its declaration goes ahead of the entity's, or of
   the Interest's; its retraction goes behind the entity's, or behind the Interest's end. The bytes of each message
   and their order stay as they were: what moves is where one frame ends and the next begins. It takes the second
   send from the sender, and from the receiver the second read of a batch.
5. **A history with no token to hand asks at once.** A watcher that asks for its history was told in two plans, its
   key in the first and its Interest after the tokens the session knows were handed. Where it knows none there is
   nothing to hand first, so both go in the first plan, in one frame. Where it knows one the two still go in two
   frames, the tokens handed between them: that is the case the measured cell `decl/wat` is, its token standing as
   the watch begins, so this step does not take its second send. DRX-10
   takes it (11).

How the fourth is held to be safe:

- the walk hands the link two changes and settles both or neither, so a link with no room owes both still;
- a pair is made up to the frame's room less 128 bytes, which the heads of the frame and of both messages do not
  reach at the widest ids, so no pair is cut into fragments;
- a frame of the two that is lost is two messages lost, in every place a build counts them;
- a link that names keys in a form of its own, a shared dictionary's or each key whole, is sent the two apart;
- a build whose links rewrite or carry each message by itself sends the two apart, as does a build whose session
  comes back over a new link, one that declares a key at its first use, and one that tells each row as it is
  declared.

The three images the bytes are judged on are all of that last kind, so none of them holds the pair, and what the pair
costs in the library's own build is not read off them. At `5c6b4385ba8` over main `4551322e15f` (M): static rows
-192 B, the client -80, the whole interface +32, that last all read-only data; static RAM 0 in each.

A client that is refused whole on its one link writes each row as it is announced, so its declaration still
goes in two frames. Its retraction goes in one.

### 10.8 What is left

| what | where | instructions (E) |
|---|---|---:|
| one neighbour's face looked for again by each stage (`next_held`, `first_bit_from`, `FaceTable`, `BlockRows`) | sent | 1,000 |
| the walk from the first owed row through every kind's table | declare, sent | 690 |
| the row written, marked owed, walked to and read again, where zenoh-pico sends from the call's arguments | sent | not split |
| the key checked as text a second time | declare, sent | 133 |

With the sums of 10.6, a declaration sent by two messages would read about 9,790 after 10.7 and 8,965 after the
second and fourth lines above (E), with threads, against 8,439. **It is not yet won**, and the rest is in the third
line, which is to be read beside zenoh-pico's four paths before a step is planned on it.

## 11. A watcher's key held back with its history: DRX-10

A watcher that asks for its history was told its key first, was handed the tokens the session knows, and then
asked: two frames. zenoh-pico does it in the same order. The key now waits and goes in the frame of the ask.

- **No new state.** A declared key's row already has a stage for a key no peer was told (`KeyexprStage::Local`), and
  every path that names a key on the wire reads it. The step puts the row back in that stage while the history is
  handed.
- **What the history's callback declares on the key tells it first.** The first entity named on such a row moves it
  to the wire and is told behind it, to every peer alike. So does the program's own declaration of the key where a
  key is told as it is declared.
- **A watcher its own callback undeclares names no key.** Its Interest's end still goes, as before this step and as
  zenoh-pico sends it.
- **Both values of `declared-key-announce` move a key by one body.** The early return of the value that tells each key
  at once is deleted. Whether a key was told is read where its row is found, so no declaration looks for it twice.
- **A client keeps the two frames.** Its one link's refusal of the key fails the declaration whole, which has to be
  known before a token is handed.

**The images** of `2d716139ec2` over main `d930f3885dd`, DRX-9 and this step together (M): static rows -224 B, the client
-176, the whole interface -112; static RAM 0 in each. They tell each row as it is declared and hold no key back, and
where no key can wait none of their code asks whether one does.

### 11.1 The cells it moves

Measured at DRX-9, `b39cd0f0879`, many threads (M). The column after is an estimate: the one-message form, and what
a second message in the same frame costs, read off the token's cells (2,343 sent, 1,448 received).

| cell | reference | DRX-9, two messages | one message | after, two messages (E) |
|---|---:|---:|---:|---:|
| a watch begun, the session that asks | 11,332 | 18,242 | 14,360 | 16,700 |
| a watch begun, the session that is asked | 3,787 | 5,473 | 3,400 | 4,850 |

The session that is asked loses by about 1,060 (E) after it and wins in the one-message form. The session that asks
loses in both. **This step is one of several and does not win the cell alone.**

### 11.2 What the asking session does that zenoh-pico does not

One token stands as the watch begins, so a key comparison should run once. The figures are the one-message
column at DRX-9 (M); what goes is an estimate.

| place | now (M) | what is ours alone | goes (E) |
|---|---:|---|---:|
| `keyexpr_walk`, `relate`, `keyexpr_chunk_relate`, `KeyFacts::of` | 1,570 | the one token is met with the watch's key twice: to decide whether a history is owed, and again to hand it. zenoh-pico meets each once, making its list | 785 |
| `next_known_token` | 407 | walked three times: decided, handed, found at its end | 136 |
| `finish_plan`, `begin_plan`, `CoreGuard::drop`, `write_told_decided` | 901 | the ask is an operation of its own after the history, with a hold and a plan of its own | 450 |
| `next_held`, `Standing::next`, `first_bit_from`, `BlockRows::row`, `next_id`, `FaceTable::get`, `held` | 1,774 | the one neighbour's face is looked for by each stage | 1,000 |
| `canon_status` | 230 | the key is checked as text a second time | 133 |
| `next_untold`, `entry`, `hold_told_slot`, `settle_owed`, `say_declared`, `owe_declared`, `tell_again` | 724 | the row is written, marked owed, walked to and read again; zenoh-pico sends from the call's arguments | not split |

The five lines with an estimate are 2,504. One message would then read 11,856 against 11,332, 524 over; two messages
14,200. So the last line has to give 524 of its 724 for the one-message form, and nothing here holds the rest
of the two-message form's 2,870. No step is started on these sums. The next places, in order:

1. the token met once: the history's own walk finds that none is owed, so the look before it goes;
2. the ask made under the hold in which the history finds its end;
3. the face found once for an operation (it serves every declaration sent).

## 12. A watch's history met once, and its frames apart: DRX-11

Four changes, each a commit, for the session that asks and for its stack.

- **A known token meets the watch's key once.** The look before a history asked whether some known token meets the
  key, and the history's own walk asked it again of each token. The look now asks only whether a face the watch's
  links admit holds a token at all.
- **The first answer is not carried on instead.** Between the look and each token handed the tables are let go of, and a
  token found then may be retracted, or its handle name another token, by the time it is handed. The walk has to read
  what stands when it hands it, so the look is the one to go.
- **The price is one hold more** where tokens are known and none meets the key: the walk finds that, and the ask is
  made as if no history were owed.
- **A plan that tells no face anything is not written.** In a build with threads every declaration wrote its plan and
  asked the tables again what each face owes. Both are skipped where no face owes, by one question.
- **What is rare stands in a frame of its own**: the walk of a history, a list told as one, and a peer that asked.
  None of them runs in a declaration that hands no history.

### 12.1 Read, and expected

**The images** of `3802488be22` over main `c1f7a59a090` (M): static rows -224 B, the client -144, the whole interface
-80, the shipped library -232; static RAM 0 in each.

| cell, two messages | reference | DRX-10 (M) | expected after (E) |
|---|---:|---:|---:|
| a watch begun, the session that asks, many threads | 11,332 | 16,470 | 15,120 |
| the same, one thread | 9,470 | 14,802 | 13,800 |

The parts of the first line: the key met once 785, the look's walk 350, the empty plan 217 (E). The cell is **not
won**.

**The frame of the declaration** is 16 B smaller in two of the images and unchanged in the third (M, read off their code).
The 304 B of the history's walk shared their place with values of up to 144 B, so 160 B were expected; other values
take the place in those builds. The library's own build is not read yet.

### 12.2 What DRX-9 made dearer, and why

Three cells grew at DRX-9 and stayed under the reference. The cause is read now (M, by function):

| cell | grew by | what grew |
|---|---:|---|
| closing a list, the second session | 678 | the owed writer's sink 204 and the settling of a told row 228, both called apart now; the walk of faces 223 |
| opening the links, the second session | 403 | the same two, 272 each, less 227 of the writer |
| sixteen puts gathered for four neighbours, a put | 636 | the send 380, the dispatch 256; one thread 380 and -192 |

The writer called its sink from three places and settled a row in three, so neither body was built into it any more.
The send stores for each message whether it lays out two. Both are for the next step.

### 12.3 The chains a declaration received stands on

Read at `12524f1fa14` and `6ea73786120` (M). The frames up to the record's reading belong to the receive path.

| scene | peak | up to the record | from the declaration on |
|---|---:|---:|---:|
| opening, many threads, first session: an entity | 3,928 | 2,784 | 1,144 |
| the second scene, one thread, first session: a token | 4,312 | 2,496 | 1,816 |

The goal of the second scene is 2,840 and 2,984. **The declaration's part cannot reach it alone**: with 1,816 all gone the
first would still be 2,496, which leaves 344 for the whole of it. This step moves neither chain.

The places of 48 B and more in the declaration's part: two copies of the spaces a key is read in, 72 B each, and a row
taken out, 64 B, in the planes' reading (frame 512); a whole key's text, 256 B, in a token's reading (frame 368) and again
in its caller's (496) where a pending get may claim it.

## 13. What the last steps left dear, and the frames of a token received: DRX-12

Four changes, each a commit, and no step of a new kind: what sections 10 to 12 read as left over.

- **What a face is owed is handed at one place.** The owed writer called its sink from three places and settled a told
  row in three, so neither body was built into it. One loop hands the one or two changes and settles them.
- **The send's 380 of 12.2 is answered on main**, by `LC-K6`: a pair is said in the byte the message's place reads
  already. This step had a second way of saying it and took it back at the merge.
- **A token's key is composed in the session's one room**, as every other declared key since DRX-8, and no longer in a
  room of its reading's frame and again in its caller's.
- **A token's subscribers are pinned in the hold that read the token.** The hand gave the session back and took it again
  to find them. One take reads the token, finds them and pins them.
- **A declaration's own row is stepped to from its key's.** A declaration marks two rows, its key's and its own, and the
  write walked every row between them. It steps from the first to the last while no third row was marked, and walks as
  before once one was, or once a link came up and is owed everything.

No old path is left beside a new one. A queryable's chain of extensions is read in a frame of its own, since only a
declaration that carries one needs it.

**The images** of `384544831d9` over its merge base `2758dc56db7` (M): static rows 0, the client -240 B, the whole interface
-416, the shipped library -380; static RAM 0 in each. The send's own change is no part of them.

### 13.1 The frames

Read off the images' code (M), `0de3fef3794` over main `4c1a0cfcb05`; sub bytes, then pushed registers.

| body | before | after |
|---|---:|---:|
| `lend_token` | 424 | 152 |
| `read_token_view` | 296 | 40 |
| `dispatch_declare_record` | 376 | 280 |
| `hand_peer_token` | 104 + 48 | 88 + 0 |
| `declare_token` | 336 | 336 |

- Of the 1,816 B a token's record stood on in the second scene (12.3), 624 go: 272, 256 and 96.
- Of the 1,144 B of an entity's record, 96 go.
- These are the images' frames. The library's own build keeps other bodies apart, and its two peaks are not measured
  after this step.

### 13.2 The cells it can move

The declaring session's walk over the rows is `next_untold` 654 and `SpanCols::next` 356 of a token declared, 1,010 (M,
main `f3acc11be02`, two messages, many threads); one thread is taken the same. Stepping costs something still, so
1,010 is the most that can go. DRX-11's own 92 on that session is in none of the figures.

| cell the main then lost | reference | wz (M) | at most less | left at best (E) | won by it |
|---|---:|---:|---:|---:|---|
| a token declared, the session that declares, many threads | 8,439 | 9,278 | 1,010 | 8,268 | by 171 at best |
| the same with a watcher standing | 8,439 | 9,390 | 1,010 | 8,380 | by 59 at best |
| a token declared, the session that declares, one thread | 7,127 | 8,645 | 1,010 | 7,635 | no, 508 over |
| the same with a watcher standing | 7,127 | 8,757 | 1,010 | 7,747 | no, 620 over |
| a watch begun, the session that asks, many threads | 11,332 | 16,021 | 429 + 208 | 15,384 | no |
| the same, one thread | 9,470 | 14,456 | 429 + 208 | 13,819 | no |
| a token declared, the session told, many threads | 6,486 | 6,641 | the second take, not split | - | not known |
| a token undeclared, the session told, many threads | 5,741 | 6,111 | the second take, not split | - | not known |
| a watch begun, the session asked, many threads | 3,787 | 4,481 | nothing | 4,481 | no |

- **What is left on the declaring session** is the one neighbour's face looked for by each stage (10.8, first line). The
  209 of `canon_status` are no second check: they are the one check of the call that makes the key, inside the cell.
- **A watch begun is a line of its own.** It loses in the form of one message too, 12,254 against 11,332 (M, DRX-11), so
  neither the number of messages nor the walk above is its whole. Its face walks, `next_known_token`, `next_held`,
  `Standing::next` and `next_id`, are 1,432 (M), and are the router lane's to change.
- **The session asked** reads two records; it wins with one, 3,268 (M). Nothing here changes how a record is read.

### 13.3 The tests of DRX-11, turned red

Each new test of section 12 was run once against the change it guards undone, in the many-thread lent-send form:

| test | the change undone | what it said |
|---|---|---|
| `a_history_with_no_token_on_its_key_is_walked_once_and_asks` | the look meets each known token with the key | "the tokens' keys are met by one walk", 0 against 1 |
| `a_declaration_writes_no_leg_of_its_plan` | the plan is written where no face owes | "and none has a leg to write", 2 against 0 |

The two of this step and the one it changed, the change undone, in the declaring lent-send form of the core and the
many-thread one of the engine:

| test | the change undone | what it said |
|---|---|---|
| `a_write_steps_between_the_two_rows_a_declaration_marks` | the write walks from the first marked row | row 1 where 897 is the next |
| `a_taken_tokens_key_is_composed_in_the_callers_room` | the key is composed in a room of the read's own | the caller's room is empty at token 2 |
| `every_lent_kind_is_read_under_one_take_of_the_session` | the hold is given back and taken again before the hand | two takes where one is |

### 13.4 Measured

`9a82d3506fd` beside `4c1a0cfcb05` (M), two messages, instructions of one operation, in a build with the lent receive
(`app-transport-lend`) on. That tip still held the send's own change, which the merge took back. The reference is met in
the build with that receive off, where a step that receives takes 65 to 81 more: the last column is the tip carried to
that build by the difference measured at `57d5640d7da`.

| cell | reference | before | after | carried, against the reference |
|---|---:|---:|---:|---|
| a token declared, the session that declares, many threads | 8,439 | 9,141 | 8,479 | 8,480, 41 over |
| the same with a watcher standing | 8,439 | 9,252 | 8,590 | 8,591, 152 over |
| a token declared, the session that declares, one thread | 7,127 | 8,611 | 7,947 | 7,947, 820 over |
| the same with a watcher standing | 7,127 | 8,722 | 8,058 | 8,058, 931 over |
| a token declared, the session told, many threads | 6,486 | 6,551 | 6,446 | 6,523, 37 over |
| a token undeclared, the session told, many threads | 5,741 | 6,010 | 5,908 | 5,987, 246 over |
| a watch begun on two chosen links, the session that asks, one thread | 18,203 | 20,441 | 18,181 | 18,181, won by 22 |
| a token declared on two chosen links, the session told, one thread | 5,728 | 6,199 | 6,099 | 6,170, 442 over |
| a watch begun, the session that asks, many threads | 11,332 | 13,331 | 13,056 | 13,057, 1,725 over |

- **The step between the two rows took 662 of the 1,010** that 13.2 gave as the most (M): the walk's first row and its last
  are still read. The two cells 13.2 called won at best are not won. One cell is won by this step, the watch begun on two
  chosen links with one thread.
- **The one thread's deepest calls rose 16 B**, eight of them (4,904 to 4,920, 4,728 to 4,744, 4,424 to 4,440). Where their
  chains were read (M, main `57d5640d7da`) each ends in a send: a put, or a reply. Of this step only the send's own change
  lay on those chains, and it is taken back, so the 16 are to go with it (D). They are not measured since.
- The same change is the 34 to 36 more an operation that sends once cost, and the 140 of a key declared for each
  neighbour (D).

## 14. What a declaration made, written straight: DRX-13

An operation that declares marks its rows owed to every face, finds the faces that owe, walks the tables for the rows it
has just made, writes them, and takes the marks off. The rows and the faces are both known where the declaration is made.
This step hands the rows to the writer, and marks only what a link did not take.

### 14.1 Where it goes

One token declared, the declaring session, two messages, one thread (M, main `f3acc11be02`; the walk less the 662 of
13.4). "After" is an estimate until it is measured. The cells' "now" is `f590f49cf7d` (M), DRX-12's tip.

| work | functions | now (M) | after (E) |
|---|---|---:|---:|
| marking every face and the rows | `owe_declared`, `note_owing`, `set_bit` | 207 | 25 |
| finding the faces | `owing_changes`, `tell_owed_faces`, `first_bit_from` | 288 | 130 |
| finding the rows | `next_untold`, `SpanCols::next` | 348 | 0 |
| writing | `tell_owing`, `write_face` | 355 | 105 |
| noting them told | `settle_owed`, `ToldRows::entry`, `hold_told_slot` | 345 | 345 |
| sum | | 1,543 | 605 |

| cell | reference | now | after (E) | if the rest costs 700 (E) |
|---|---:|---:|---:|---:|
| a token declared, the session that declares, many threads | 8,439 | 8,453 | 7,515 | 7,610 |
| the same with a watcher standing | 8,439 | 8,565 | 7,627 | 7,722 |
| a token declared, the session that declares, one thread | 7,127 | 7,931 | 6,993 | 7,088 |
| the same with a watcher standing | 7,127 | 8,043 | 7,105 | 7,200, 73 over |

The many-thread form also drops `owing_faces` and part of `write_told_decided`, 140 more (M less E). The reading of the
two rows, `say_declared` 192, stays.

### 14.2 What goes and what stays

| body | goes | stays |
|---|---|---|
| `SessionTables::owe_declared` | the call each declaration makes | the mark, of the faces that did not take a row |
| `SessionTables::tell_again` | its mark of every face | the row told to no face from there on |
| `ToldRows::owed_between` | the field and the step between a declaration's two rows (13) | the span |
| `write_owed` | the key and the entity of a debt handed as one, its second walk | the walk of the debts, a retraction and its key's as one |
| `Replays::announce` | the mark, and a client's own write of it | the hand of the row to the operation's rows |
| `Legs::whole`, `Plan::whole` | the fields, which the operation's rows hold | |
| `tell_owing` | its own offer of a change to a link | a replay's turn, and the answer to a refusal |
| `tell_owed_faces`, `write_told_decided` | their run where no face is left owing | the debts of the faces that have some |

The one new body, `Replays::tell_made`, tells the rows; it offers a change to a link by the function `tell_owing` offers one
by. A debt's key and entity go in two frames, as zenoh-pico sends them always, and its walk reads the rows between the two
again, the 662 of 13.4: a declaration that met a link with no room, or a place another send held, pays both.

### 14.3 The five cases

A face is written straight where it is up, its replay is done and it is owed nothing. Every other face has the rows
marked, as before this step, under the same take.

| case | what holds |
|---|---|
| one face of several refuses | Each face's answer is its own bit: those that took a row are told it, the one with no room is marked, and a refusal is answered as a debt's is. |
| a declaration made in a callback | The callback holds nothing of the session, and the link's place is tried and not waited for, as now. A place its own thread holds leaves the rows marked. |
| another thread's send stands ahead | The place is held, so the rows are marked under the take, and the face's word says so before the lock is let go of. The holder, or this operation once the place is free, writes the debts in their order. A later declaration finds the face owing and is marked behind them. |
| closing | A face that is not up is written nothing and is marked. The next link starts from a told set emptied. |
| a replay after a link comes back | The face's replay is under way, so the rows are marked, and the replay's turn tells them among the rest. |

**A link that ends in between.** A row is told to a face only after its link took it, and what was not taken is marked,
both before the session's lock is let go of. A link's end empties the face's told set under that lock, so no row stays
told over a link that is gone, and none is left neither told nor marked.

**The peak.** The operation's rows are 40 bytes in the frame of the call that declares (D: four rows of eight and the one
that fails whole; 48 where an open takes a plan), and a plan's whole marks go. The writer's own frame stands where
`tell_owing`'s stood, one frame above the link's write, and calls it no deeper. Below 64 bytes more (E); the peak measured
decides.

**A refusal that takes the declaration back** (a client's) is found under the take in both forms, and is answered to the
operation as the plan's write answered it.

## 15. An undeclaration received, its id found without a walk: DRX-14

One cell of the received declarations still costs more instructions than the reference where both name a declared entity
by its whole key: a liveliness token undeclared, the session that watches the space, many threads, 4,963 against 4,217 (M,
main `0db17f6ad93`). The steps below were to take back 799 (E), 53 more than the 746 it is over. Without the record's step they
take back 729, 17 too few, so the section is open for one step more. Each is one body that goes, and none of them makes a
second one beside it.

| step | what goes | read on (M) | taken back (E) |
|---|---|---|---:|
| ids | the walk of a peer's rows for an id it has just made, or names while it is the newest | `find_id` 62, `bind_place` 144 of a token declared | 15 here, 120 for a token declared |
| token | the subscriber table's body and the listeners' for a record of a token | `dispatch_declare_record` 187, `dispatch_record_unclaimed` 75 | 150 |
| chain | the general walk of a chain that holds the one entry the document knows, and the second read of its body | 525 | 425 |
| record | the second lending of a run of records | `lend_view` 394 to 443 | withdrawn: 0 |
| pins | the kind asked of each row of a watch | 268 | 78 |
| detach | the next place and the drop asked of a row that is taken out | `detach` 106, `take_lent_id` 94 | 40 |
| state | a state of the walk read twice | `walk_read` 105, `take_held` 61 | 21 |

The record's step was made and is not landed. One body that lends every kind of record needs the frame of the largest of
them at once: 704 bytes, where a declaration takes 480, an interest 512, a final answer 208 and an extension's record 224. The images
grew by 184, 212 and 164 bytes (nostd, pdef, api) where the estimate was 900 fewer (M).

The chain's step leans on the codec runtime and lands with the pin that carries it. The figures of the undeclarations are
read again on the released profile's form, which also names a retraction by its whole key, before the table is closed.

### 15.1 The ids

A peer's rows of one kind hang on a chain in the order it made them, and to find an id was to walk from the first; a peer
that numbers its declarations as it makes them names the newest most often, at the far end.

The step as first made put both ends in the head: the last row and the count, the last row's link leading to the first,
and a bit that says the ids climb. It landed on a count of its instructions and was read after, where it lost (M, one
thread, twenty link orders, before the run of 15.2):

| flow | before | with the circle |
|---|---:|---:|
| a sample on one of 2 keys, gathered | 29,989 | 30,749 |
| a sample on one of 8 keys, gathered | 30,517 | 31,373 |
| a sample on one of 14 keys, gathered | 31,587 | 32,311 |
| `decl/mat`, session 2 | 3,698 | 3,757 |
| `decl/wat`, session 2 | 3,984 | 4,043 |

To read the first row was to read the last row's link first; a lookup answered the row, its place and the place before it
through memory; and it kept a frame for the one walk it may call. A lookup of the run took 49 instructions, 8 of them the
frame, 9 the link of the last row, 12 the place and the three stores (counted from the assembly).

So the circle is gone. The head holds the first row and the count, as before this section, and the run of 15.2 answers
what the circle was for:

| case | what is read |
|---|---|
| an id of the run | the first row and its note |
| an id past the run, the run being the whole table | the same, and that the last row links to none |
| any other | the rows past the run, one body of the walk (`walk_past`) |
| a new row | linked past the run's end, found by counting; past other rows where there are any |

Two lookups ask it: `row_of_id` answers the row alone, and `place_of_id` where it lies, which only taking it out asks.
Each answers in a register, and neither keeps a frame for the walk. The bit that said the ids climb is deleted: a table
that is one run knows as much, and no other was measured to need it.

Memory: the head is as large as it was and a row's link is the one it had, so no table grows.

### 15.2 The run

The ids step leaves one walk: an id between the first row and the newest. A sample that names its key by an id looks
that id up, so a peer that declared N keys and publishes on them in turn walks (N + 1) / 2 rows for a sample. Counted
from the assembly of the api image, a lookup is 19 instructions for the first row, 2 more for the second on and 11 for
each row walked.

A peer counts its ids up and a pool hands its slots out in order, so the rows of a table start with a run: each row one
slot and one id past the row before. The first row's slot notes how many rows follow it so. An id of the run is found by
counting: its slot is as far past the first row's as its id is past that row's, and no row between is read.

| keys a peer declared | a lookup before (counted) | a lookup by the run (E) |
|---:|---:|---:|
| 2 | 25.5 | 20 |
| 4 | 37 | 20 |
| 8 | 59 | 20 |
| 14 | 92.5 | 20 |

| case | what happens |
|---|---|
| a row bound one id and one slot past the run, the run being the whole table | the run is one longer |
| a row bound past a gap, or in a slot another table's row lies before | the run stays, and the walk starts past it |
| a row of the run taken out | the run ends before it; the first row taken out hands the rest on |
| a pool that holds no row | its slots are handed out from the first again, so a table filled again is a run again |

The note takes the word a slot map's slot counts its generations in. No handle names a slot of a chain, so a chain
counts none; a chain's slot is read through a type of its own (`ChainedMark`), which alone reads the word as a run.
Memory: a slot is as large as it was, and a pool's head keeps the count of slots it touched in the span it had, whose
bytes are rounded up to sixteen.

What goes: the walk of the rows of a run. The one walk left starts past it, and serves the two lookups and the bind.

### 15.3 The token

A peer's declaration of a liveliness token, or its undeclaration, was handed to the body that keeps the peers' subscribers
and queryables, which reads it, finds it is of neither kind and answers what it says beside its body; then to the
listeners on tokens, whether there are any or none.

A token has an arm of its own. What a record says beside its body, an Interest answered, is read there by the one line the
tables read it by; the listeners are handed the record where one is installed.

| a record of a token | before | after |
|---|---|---|
| the tables of subscribers and queryables | asked, and answer nothing of it | not asked |
| the listeners on tokens, none installed | asked, the key resolved for none | not asked |
| the listeners on tokens, one installed | told | told |
| a key past the room, none installed | counted as not told | not counted: nobody was to be told |

Memory: none.

### 15.4 The detach

A row taken out of its table had its run cut before it was unlinked, in a body that asked again where the row lies. The
two are one branch now: the row's place says which link is written and whether the run is.

| the row taken out | before | after |
|---|---|---|
| the one row of its table | the row after it, the first row's run, the link and the count | the head set to that of an empty table |
| the first of several | the row after it, the run, both written | the same, the place asked once |
| any other | the row after it, the run, both written | the same, the place asked once |

A peer that declares one entity of a kind and lets it go is the first line, and is what the undeclarations of a token
and of a subscriber measure: 63 instructions of the body before, 31 after (counted from the assembly of the pdef image).

What goes: the body that cut the run (`cut_run`) and its second compare of the row's place. Memory: none.

## 16. The bound of matching listeners read off the filters: DRX-15

In a build that reserves matching listeners for a writer (`filter-listeners`, which the extension profiles select and the
default ones do not), a listener is declared under a bound: the listeners that stand and those a writer was promised. The
listeners that stand were counted by a walk of the table of entities, though each writer's filter keeps the count of its
own, and the other filters were walked beside for what each is owed.

One walk of the filters answers it. Each needs the more of what stands on it and what it was promised, and the one
declared on counts one more.

| declaring one listener, or reserving some | before | after |
|---|---|---|
| the table of entities | walked whole | not read |
| the filters | walked for what each is owed | walked for what each needs |

What goes: the count of the entities of the listeners' kind and the reading of what a filter is owed (`listeners_owed`).
A build without the feature judges no such bound and holds none of this, so no cell of the default profiles moves by it.
Memory: none.

## 17. An answer reads the kinds it was asked: DRX-16

An Interest names the kinds of declaration it asks for. The walk that answers it read every row a peer may be told of, the key
expressions and the four kinds of entities and the write filters, and what was handed a row then dropped one of a kind not asked. The
walk is told the kinds now and goes past a table not asked without reading a row there. Each table keeps its place in the order, so
an answer that stopped for want of room goes on from where it was, and the kinds reach the wire in the order they did.

| an Interest for one kind | before | after |
|---|---|---|
| the tables of what a peer is told | each read to its end | the asked one read, each other passed by one test |
| a row of a kind not asked | read, its key lent, dropped by the answer | not read |
| a face that came up | every table read | the same: its walk asks nothing of the kinds |

What goes: the answer's own test of the kind it was handed, the group's (`MemberAsk::names`) and the link's, and the group's test
for key expressions. Memory: none.

Not measured.

## 18. A row taken in one body: DRX-17

A row a peer's declaration takes is a slot of a chain table, which no handle names and whose cell its
owner writes. It was taken by the body that takes a slot of a table with handles, so each take made a
handle of the slot, a description of the cell and a place in it, and read none of them. Instructions of
one row, counted along the path of a free slot in the `api` image of main `fa15374d30a`:

| | before (M) | after (E) |
|---|---:|---:|
| `ChainSlots::take` | 24 | 28 |
| `take_span_slot`, with the description | 36 | 0 |
| `SpanCols::place` | 12 | 0 |
| `RawSlots::take`, with the handle's word | 36 | 0 |
| a row | 108 | 28 |

The two steps the bodies share stay one each: a free slot off the list (`Core::take_free`), and a slot
added after the last (`add_slot`), which the tables with handles wrap in theirs (`add_span_slot`).
What goes: the cell's writer that writes nothing, and the stride a taker handed in, which the head
already keeps. Memory: none.

## 19. A declaration handed on in one frame: DRX-18

- **The observer's entry.** An engine hands a Declare to the observer at one place, and the frame
  between the two was a call, the registers it kept and the arguments again: about 50 of the 246 the
  two bodies ran for a watcher's own key (E, counted there). It is written into its caller.
- **A kept key's block.** The walk of the key arena asked each block of its kind and of its length. Both
  lie in one word, one over the other, so one compare asks both: about 5 of the 22 a block (E).

Not measured. A stack bound reads the two frames as one: what runs beside the observer in the caller,
the lending of a token, now stands on both.

## 20. A refusal said by the dispatch: DRX-19

A build that writes a log tells of a declaration its peer's rows refused. The engine learnt it by reading the rows' count
of refusals before the dispatch and again after it, finding the face, the kind and the table each time; the lending of a
token read it twice more. The rows know as they refuse, so the dispatch now answers it, beside whether the declaration
moved what the write filters read: two bits of one byte (`DeclareCame`), handed up the calls that handed up the one.

| a declaration received | before (M, fa15374d30a) | after (E) |
|---|---:|---:|
| of a key, a subscriber or a queryable | 24 | 4 |
| of a token | 106 | 16 |

What goes: `dropped::refusals`, both readings of `DirectSink::declare` and both of `lend_token`. A build that writes no log
read no count in the engine and holds what it held. Memory: none.

## 21. A whole key answered, and a row bound, in one call: DRX-20

Three calls that a received declaration made for an answer its caller held (instructions counted along the path in the
`pdef` image of main `fa15374d30a`):

| | before (M) | what it did | after (E) |
|---|---:|---|---:|
| `resolve_rows` of a key the frame holds whole | 30 | kept its registers to find the id 0 | 0 |
| `bind_place` behind `bind_lent_place`, its one caller there | 17 | handed the same arguments on | 0 |
| `walk_past` of a table whose rows are one run | 24 | found no row after the run | 0 |

The first is a step of every declaration on a whole key, the other two of every row bound; an unbind of an id past the
run saves the last. The whole key is answered at the seven places the resolver is written into, which each hold the test
once. A table of rows whose ids do not follow one another walks as before.

Not taken: the walk of the key arena beside a new key (`KeySpace::kept`), which two bodies call. Memory: none.

## 22. A told row read once as it is written: DRX-24

What each peer was told of a row lies in the row since the told slots went. Its writers mark a face in it and then let a
second body read the row again, to learn whether any face is still told it: the slot found anew in its table, twice where no
face is. The writer holds the row, so it says what its write left (`Left`), and only a row that went and is told to none any
more is looked for again, to let its slot go.

| in one declaration of the session's own | before (M, dbbe7bbae9b) | after (E) |
|---|---:|---:|
| `told_row` in a declaration that writes four told sets | 9 calls | 5 calls |
| `told_moved` | 186 | 60 |

Two more lookups of an answer the caller held:

- **The id a key is named by.** A key of the dictionary is declared under the dictionary's own id for it. Its name on a link
  was found by its text all the same, a search that compares whole keys. The entry of the id it is held under is looked at
  first, and the text searched only where that entry is another key's. A search by text no longer asks the last key first,
  which only the making of a dictionary gains by, nor whether a key ends where a character does.
- **Whom a key is told to.** What asks, before a key is told, whether any face hears of it finds the key's row. A
  session that holds no dictionary has no key every peer holds, so it is not asked there.

What goes: the second lookup in `told_moved`, and the settling of a debt asked of every row told to no face. Memory: none.

Not measured.

## 23. An Interest no one reads, lent to no one: DRX-25

A link whose session answers no peer's Interest (`interest-answer` off, the default) dropped each one it was handed. The walk
had read it into its view, laid the view out in the place it is lent from, made the record and handed it to the sink, which
matched its kind and let it go. zenoh-pico's unicast session reads one and drops it too
(`vendor/zenoh-pico/src/session/interest.c` @ `// Nothing to do on unicast`), so its read is a cost both pay.

The walk now asks its host before the read whether it does anything with an Interest (`EventSink::passes_interests`). One
it passes is read by the same body and judged by the same hook, with the same refusals, and the walk goes on past it.

| in the read of one Interest | before (M, the `pdef` image of tree 0f20eae3937b) | after (E) |
|---|---:|---:|
| the body's bytes past the read and before the frame's end | 631 | 0 |
| instructions | 151 | 60 to 90 |

Still handed: one of a group, one the session's ingress rules judge, one whose key interests the link keeps
(`south-on-interest`), and one a build counts or strips a namespace of. What goes: the dispatch's drop of an Interest nobody
reads, which is now met only behind those. Memory: none.

Not measured.

## 24. A token told its own planes alone: DRX-26

A peer's token its engine takes ahead (`TakenAhead::tokens`) is bound, read and lent before the observer's dispatch. The
dispatch then took it through the body of every other kind all the same: the two id spaces lent, the session's half of a
matching verdict and the kind asked, to end at the listeners on tokens, of which the engine has none, and at the one bit
that says the peer answers Interests. zenoh-pico's token reaches its liveliness subscribers and nothing beside them
(`vendor/zenoh-pico/src/session/liveliness.c` @ `_z_liveliness_process_remote_token_undeclare`).

A token leaves at its own exit now. One small body (`SlotObserverOf::token_of_record`) tells the listeners on tokens, where
any is installed, and the pending snapshots their caller left them, and reads the Interest the record names. The dispatch
that takes no token ahead ends a token's planes by the same body, so the arm it had among the other kinds is gone.

| in a token received (81988fb4501f, one thread) | before (M) | after (E) |
|---|---:|---:|
| `dispatch_declare_record` with a key's record in the same frame, declared | 196 instructions, 22 lines | |
| the same, undeclared | 117 instructions, 13 lines | |
| the token's own part, the key's taken off | 7 lines | 2 lines |

What goes: the token's arm of `declarations_of_record`, and the id spaces lent to a record no plane resolves. Memory: none.

Not measured.

## 25. A token read where its news is written: DRX-27

An engine that hands a token out itself asked three bodies for its news: the one that finds the face's tables and the room
the news is written in, the one that reads the declaration or the retraction, and, through a table of calls, the one that
writes what was found. The middle one stood apart for a second reader, the fan to the subscribers told at once, which a build
that takes its tokens ahead never calls.

| one token received (81988fb4501f, one thread) | before (M) declared, undeclared | after (E) |
|---|---:|---:|
| `lend_token` | 84 instructions, 11 lines; the same | |
| `read_token_view` | 83 and 8; 69 and 9 | |
| the two in one body | 167 and 19; 153 and 20 | 130 and 15; 115 and 15 |

What goes: the call between them with its eight arguments, and the call through the table for the news. A build that tells its
subscribers at once holds the same reading in that caller. Memory: none.

Not measured.

## 26. The rows pinned in the body that calls them: DRX-28

Every producer that pins under its own hold (a Push, a put of the session's own, a token, a verdict) went through
`pin_and_call`, a body between it and the hand-out that made the room of the calls, asked for the first pin, let the hold go
and called `call_pinned`. The hand-out already pins again where a room was full, so it takes the first pin too: the producer
hands it the hold.

| one token handed out (81988fb4501f, one thread) | before (M) | after (E) |
|---|---:|---:|
| `pin_and_call` | 36 instructions, 3 lines | 0 |
| `call_pinned` | | 14 more, 1 line more |

Memory: the frame of `pin_and_call` no longer lies under a callback; its room of the calls lies in the producer's frame.
A walk whose rows its caller pins says so and is handed out as before.

Not measured.

## 27. A key named by the dictionary's id keeps its name: DRX-30

A link that names keys by the dictionary every node holds asked, for each entity it told, how the key goes on the wire.
The key came with the dictionary's own id already, the key step having declared it under that id. `shared_wire_under`
found the entry of the id, compared its text with the key's, weighed the id against the literal and answered an id, out of
which the caller built the name again, comparing the text a second time.

None of that can change the answer. A node declares no key but the dictionary's under an id of the dictionary
(`OwnIds`), which the retraction already goes by, and an id takes at most three bytes, as many as the shortest literal.
So `key_wire` asks whether the id is one of the dictionary's and the name the caller holds stands. An id with a rest after
it names a prefix, and is still set against the longest entry by the text (`shared_wire`).

| measured before the step (63f5c2993dd, one subscriber declared to a peer, two sessions, one thread) | instructions | L1 misses |
|---|---:|---:|
| `shared_wire_under` | 161 | 9.2 |

Body deleted: `shared_wire_under`. No memory changes.

The step itself is not measured.

## 28. A declaration told with fewer bodies: DRX-32

A table of the lines one declaration runs (8392b127fc3, one thread, the full feature set, two sessions) named three things
the telling did that say nothing to a peer:

| what | where | measured before the step |
|---|---|---:|
| the change a face is told, copied out of the answer of the tables | `tell_made` | 37 instructions, 223 bytes of code |
| a call for each declared row, to hand it to the operation | `hand_declared` | 33 instructions of a subscriber's two rows, 18 of a token's one |
| a call at each end of an operation, to find that no face is owed anything | `tell_faces_owed` | 53 instructions, 3 lines |

The change is read by reference where `owed_as` answered it. `hand_declared` is laid out in `announce`, and once more in
the body that tells a declaration again. The question at each end is asked where it stands: the set of the faces owed
something and the operation's own rows. What answers it otherwise is `write_faces_owed`.

What a call promises stands. A client's declaration is written under the take that made it, and the refusal of its link is
the call's answer; the end of the operation writes only what a link had no room for.

Bodies deleted: `hand_declared` and the asking half of `tell_faces_owed`. No memory changes.

The step itself is not measured.

## 29. A declaration read against no filter where none was ever made: DRX-31, withdrawn

For every subscriber and queryable a peer declares, the session asks through a thin callback whether the key meets one of
its own write filters or a key held back for a match. The step answered off the count of those filters' moves
(`FilterMoves`) where none was ever made, and did not enter the callback.

It was measured on both threadings before it was landed, and no case fell:

| form | cases that fell | cases that rose | by how much |
|---|---:|---:|---|
| one thread, default | 0 | 16 | +2 to +6 instructions an operation, all of them with one session or an open |
| several threads, the named profile | 0 | declarations and undeclarations of one session, opens, recovery, liveliness queries | +5 to +40 an operation, +483 in all |

Before the step only its image was estimated, -16 to +32 bytes. That the callback is entered with no filter ever made was
read off the source and the size of the callback, 526 bytes, and not asked of a case. The callback is 77 instructions of
the declaration of a subscriber a session receives (2505b20893b, several threads, default). That case rose by 2 and did
not fall by 77, so the callback still ran: the count is past its start there, and the comparison is added to the call.
Why the opens rose is not known: no table of theirs by function was made after the step.

No body would have been deleted. Nothing of it is in the tree.

## 30. No filter judged where none stands: DRX-33

A declaration and an undeclaration of a subscriber or a queryable move what the write filters' verdicts are read off, so
the hold that lets the session go judges every filter again. Where the session keeps no filter there is none to judge, and
the body forgot the prepared puts and the plans, cleared the words of the filters that went and called the body that tells
the listeners all the same.

A hold that finds no filter kept and no word of one written leaves after it has noted what the verdicts stand at and
looked at the keys held back for a match. The question whether a filter is kept stood in the body already and is only
asked earlier; the second one, whether a word is written, is asked where none is kept. So a session with a filter asks
nothing it did not ask before. An operation that moved no listener's status no longer asks whether its kind is counted a
second time, nor calls the body that tells the listeners.

| measured before the step (da8726c649a, one subscriber declared, two sessions, one thread, the full feature set) | instructions | lines run |
|---|---:|---:|
| `write_verdicts_at` | 83 | 12 |
| `keep_words` | 36 | 4 |
| `matching_moved`, which stays | 25 | 3 |
| `tell_matching` | 3 | 2 |

Read off that table the step takes about nine to eleven lines from the case, as an estimate. No body is deleted and no memory
changes.

The step itself is not measured.

## 31. The key a declaration keeps taken with no call: DRX-34

An entity's row is written after the declaration of its key was found or made, and that declaration keeps the text the row
needs. The row asked the key arena for it through `key_beside`, which compared the two texts and answered one holder more
of the block. The row's own write, `write_row`, does so where it stands, and calls the arena only for a text the
declaration does not keep: one whose declaration covers a prefix of it, or none. Where a policy's keys are each their own
text nothing is compared, and the row makes its copy as before.

A declaration named by no key of the caller's asked `keyexpr_row_at` for the declaration of the id 0, which names none.
The answer is now given at the caller.

| measured before the step (da8726c649a, one subscriber declared, two sessions, one thread, the full feature set) | instructions | lines run | lines if they lay together |
|---|---:|---:|---:|
| `key_beside` | 46 | 5 | 2.1 |
| `keyexpr_row_at` | 19 | 3 | 0.6 |

The search of the arena's blocks (`kept`, 6 lines) and the making of a block (`block`, 7 lines) stay two bodies. A
declaration searches, looks for its row, and makes a block only once the table has room for the row; making it with the
search would take room for a declaration that is then refused.

Body deleted: `key_beside`. No memory changes.

The step itself is not measured.

## 32. A change sent by one body: DRX-35

A change told to a face went through four bodies between the walk that reads the tables and the session's send of its
kind: `Offer::change`, which laid out what is said and three cells for its answers; `Reach::send`, which chose the link;
`lend_on`, which lent the link's session to a send behind a table of functions; and `OwedSend::send_to`, which read what is
said again, asked for room and read the answers. The change itself was then written by `send_change`. What the four pass on
is one change, and its answer is one word (`Wrote`).

`send_change` is now the one body of a change: it asks for room as its caller says, makes the message, and answers with
the word. `Reach::send` chooses the link and runs it in place, with no table of functions. A session told at once calls the
same body. A gossip list, a question to the gateway and a keep-alive are no changes: each calls its own send of the
session.

| measured before the step (da8726c649a, one subscriber declared, two sessions, one thread, the full feature set) | instructions | lines run | lines if they lay together |
|---|---:|---:|---:|
| `Offer::change` | 54 | 5 | 2.9 |
| `Reach::send` | 42 | 3 | 2.3 |
| `lend_on` | 36 | 3 | 1.5 |
| `OwedSend::send_to` | 60 | 10 | 3.3 |
| `send_change` | 70 | 7 | 4.2 |

The estimate is six lines and about sixty instructions: `lend_on`, the second reading of what is said and the three cells
go whole, and the asking for room moves into `send_change`.

Bodies deleted: `OwedSend` and its send, `Said`, `Told`, `Beside`, `lend_on`, `send_on`, `lent_took`, `tell_face_by`, and
`ControlMsg` with its module. No memory changes.

The step itself is not measured.

## 33. A declaration told as it was answered: DRX-36

A declaration found or made its key's declaration, wrote the entity's row, and answered the two rows. Its caller then told
each by reading the row again: which kind it is, whether it is told to a peer, its key, the declaration that names the key and
whether the peers hold that, the links it is told on, and once more for the groups. All of it was known where the row was
written.

`SessionTables::declare` now answers it (`MadeSays`): the declaration of the key by its id and how many bytes of the key it
covers, and the entity by its id, how its key is named (`KeyShape`, which a plan kept already) and the facts it is told with,
with the links of both. It holds no text. The key is the caller's own, which the operation's legs carry, so what is told is
built where it is sent with no look at the tables. A key declared alone answers the same.

Both telling paths read it: the one that sends each change as it is made and the one that tells the rows once the operation
has decided. A liveliness subscriber handed its history first asks in a later take: it keeps the value, which stays true while
its row stands, as that row holds the declaration its key is named by. One whose row holds another is left to the reader.

The reader (`declared_as`) stays the one body for what no declaration has just answered: the replay of a new link, a row owed
to a link that had no room, a key told again, a write filter, an aggregate. Where the operation takes its declaration back
the value is dropped, so a row that went is told by nobody.

| measured before the step (da8726c649a, one subscriber declared, two sessions, one thread, the full feature set) | instructions | lines run | lines if they lay together |
|---|---:|---:|---:|
| `say_declared`, four calls | 586 | 13 | 9.2 |
| `tell_groups_declared` | 54 | 3 | 0.8 |

The estimate is 7.6 lines: seven tenths of the two bodies, less three lines that write and read the value.

Body deleted: `untold_entity`. In each declaration's call `say_declared`, `entity_as`, `told_on` and `links_of` no longer run for the
rows it made. No row and no table grows; the value is `MadeSays` on the stack of the declaration and of what tells it.

A test build holds every value told to what its row says, on both paths.

The step itself is not measured.

## 34. A history read by the facts its row keeps: DRX-37

A liveliness subscriber declared with a history is handed the tokens its session knows. The walk that finds them asked each
token's key against the subscriber's by the two texts alone, and where the two are equal the answer is whether the text is a
key, so the whole text was scanned again. The subscriber's row was given that answer as it was declared (`KeyFacts`), and a
sample or a query matched against it already reads it there.

The walk now asks with the row's key and its facts (`EntityKey::asked`), the peers' tokens and the session's own alike. A
snapshot, whose key no row keeps, asks as before.

| measured before the step (da8726c649a, one liveliness subscriber declared where one token stands, one thread, the default form) | instructions | lines run |
|---|---:|---:|
| `KeyFacts::of`, two calls, of which the walk's is one | 260 | 4 |
| `relate` | 34 | 4 |

The estimate is 150 instructions and the four lines of `relate` where the token is on the subscriber's own key, and nothing
where no history is asked or the keys differ.

No body is deleted and no memory changes.

The step itself is not measured.

## 35. The refusals of a declaration behind its body: DRX-38

A declaration that succeeds stepped over the code of every way it may be refused, laid out where each is met: a key too
long, a full table, an id that is spent, a link set the session does not honour, a session that closed, a link that refused
the message. A line that holds some of both is brought in whole for the part that runs.

| body, one subscriber declared (da8726c649a, two sessions, one thread, the full feature set) | bytes of refusals in the lines that run | lines |
|---|---:|---:|
| `declare` | 222 | 3.5 |
| `write_row` | 191 | 3.0 |
| the door's own body | 186 | 2.9 |
| `decided_apart` | 194 | 3.0 |
| `declare_keyexpr_on` | 268 | 4.2 |
| `declare_row` | 239 | 3.7 |
| together | 1,300 | 20.3 |

The bytes are measured; which branch they are of is read from the source. A line that holds nothing that runs costs nothing
and is not counted.

Each such branch now says it is cold where it is taken (`core::hint::cold_path`), so the compiler lays it past the end of the
same body. No body is made for it and nothing is handed across a call. A closure handed to `map_err` says nothing of the branch
of the body it is handed to, so a refusal of the tables is written as a match (`or_refuse!`). The telling of the rows
(`tell_made`) and the end of an operation say the same of a face that went, a link with no room and a face left owing.

The closed key gate is the one case that is not a refusal. Each declaration read which kind of entity it makes before it asked
the gate, which an open gate answers alike for every kind. It now asks first whether the gate is closed, and the rest is
`admit_closed`, out of line.

Left as they lie are the branches some other kind of entity or some other declaration runs, 23.8 lines: said cold, they would
cost those more than they give here.

The estimate is 14 to 16 lines a declaration, seven tenths of the 20.3 and the 2.7 of the gate. The step itself is not
measured.

## 36. A let-go finds the verdicts as they stand where no filter does: DRX-40

A hold that declares a subscriber or a queryable moved the count the write filters' verdicts are kept by, whether or not a
filter stood to be judged. Its let-go then read every part anew, noted them and left (120 instructions, 8 lines a declaration
at 7e2d4f33dbc, threads, measured).

The count moves for such a row only while a filter stands now. A filter declared or undeclared moves it whatever stands, so
one declared after such rows is judged by them, and its plan is made after the move. The question is asked once, where the row
is written, and the let-go is asked one less: the subscribers' epoch moves with the count wherever a filter could read it, so it
is compared where the verdicts are written and no more at every let-go.

A session with a publisher asks one word more for each subscriber or queryable it declares and compares one count fewer at each
let-go. The estimate is 80 instructions and 5 lines for each subscriber or queryable declared or undeclared where no filter
stands. The step itself is not measured.

## 37. No verdict written before a link came up: DRX-41

A publisher declared before the session's first link moves what the verdicts are read off, so its let-go judged its filter and
wrote its word. No peer had said anything by then. Where the session refuses a write for want of a link, the word said that
nothing is held back, which is what a filter with no word is read as.

| the let-go of a publisher's declaration before a link stands (7e2d4f33dbc, code lines, measured) | threads | one thread |
|---|---:|---:|
| `write_verdicts_at`, a session with a publisher | 19 | 23 |
| `write_verdicts_at`, a session with none | 8 | 8 |
| `keep_words` | 4 | 4 |
| `transport_under` | 4 | 6 |

The let-go now leaves such a filter with no word, as it leaves a session with no filter. Three things have it judged as
before. An entity of the session's own may be one the filter counts or a listener that is owed its answer. A port that listens is a transport. A
session whose policy sends a write whether or not a link is up holds back by the answer. The link that comes up moves the count
of the links, so its let-go judges every filter.

A put before the first link finds no word and is answered by the take that refuses it, as a put whose filter let it on was.

The estimate is 15 to 20 lines for a session that declares a publisher before its first link. The step itself is not measured.

## 38. A retraction shuts the filter its declaration opened: DRX-42

A peer's declaration that meets a write filter moves the count the filters' kept answers are read under, and only the filter it
opened kept an answer under the new count. Every other filter walked the peers' rows again though its answer could not have
moved. A retraction had every filter walk them. A session with two publishers on two keys, one subscriber of the peer's left
after the other went, one matching listener (f428329359f, threads, profile build, instructions, measured):

| what judges the filters again after the retraction | instructions |
|---|---:|
| `write_verdicts_at` and `write_filter_row_open` | 577 |
| the relation of two keys, twice | 194 |
| `RemoteDeclPeer::reaches`, twice | 153 |
| `any_declares`, twice | 101 |
| `own_reach` | 57 |

The reference library relates the key that went to each local interest and drops the one target it named by its id. It reads no
other row.

The peer's row already keeps whether its key met a filter as its declaration read it, under the count of the filters' moves.
It now keeps which one, where it met one alone, in bits of the same word that were not used. No filter keeps a count or a list
of rows: the mark comes and goes with the row, so nothing can be added or taken twice.

A filter keeps one of four answers in the byte that held one of three: nothing, shut, open, and open by one declaration. The last
is what a declaration makes of a filter that stood shut, and a second one makes it open. So:

- a declaration that meets one filter opens it, and every other filter's answer stands under the new count;
- a retraction whose row names one filter shuts it where that filter is open by one, and has it read again where it is open
  otherwise; every other filter's answer stands.

Four things have the filters read the rows again, as before: a key that met several filters, a filter declared or undeclared
since, rows that miss a declaration, and an id declared again on another key. A peer's first answer to an Interest does too,
because its rows are then read by another rule. A build with a router reads the router's tables for every filter and keeps no
answer this way.

The estimate for the scene above is 448 instructions less for the two walks and 70 more for the marks. A session with one
filter loses one walk of about 110. The step itself is not measured.

## 39. A listener's verdict is walked for once: DRX-43

A matching listener is told a change of its status by a walk of the entities' table that takes the first listener owed one.
After the call the engine took the session again and walked the whole table once more, in case another listener was owed or
the status had moved while the call ran. A session with one listener found nothing there every time. The same scene as in
section 38 (f428329359f, threads, profile build, instructions, measured for the two walks together):

| what the walks run | instructions |
|---|---:|
| `pin_walk` | 220 |
| `PinReach::reaches` | 85 |
| taking the session and letting it go, for each walk | about 77 |

The reference library calls its listener once and reads nothing after it.

The walk already goes on to the table's end after it took a listener, so it now says whether it saw another one owed. A status
that moves while the call runs is the other reason. The walk that finds it cannot begin a second call of the same listener, so
it leaves a mark in the word the listener's calls are counted in, in the one atomic step that reads a call running there. The
end of the call takes the count down and reads the mark in one step too. Whichever comes first, the change is told once: the
end sees the mark and walks again, or the walk sees no call and begins its own. The end of every other call tests one mask
where it compared two values.

A listener told as it is declared is followed by a walk only where the same change left another listener of its filter owed.

The estimate is 273 instructions less for each status told, with the walk's share of the table's steps in it. The step itself
is not measured.

## 40. The arms no declaration of the scenes runs: DRX-44

A publisher declared with a matching listener on a link that is up misses 34 lines more than the reference library does. The
bytes that run in its lines would lie in 304 of the 505 lines it touches, and four bodies hold most of what does not run beside
what does (6217813ccf0, threads, profile build, one declaration, measured):

| body | lines that run | lines if they lay together |
|---|---:|---:|
| `SessionTables::declare` | 40 | 23 |
| `decided_apart` | 21 | 13 |
| `declare_row` | 21 | 15 |
| `declare_keyexpr_on` | 19 | 12 |

Most of what lies between is run by another kind of entity, and stays as section 35 left it. The step takes the arms that none of
the five declarations read line by line runs (a subscriber, a queryable, a token, a liveliness subscriber, a publisher with a
listener):

- a declaration found by its name, for an entity whose caller holds its key declared, was laid out twice in `declare`. It is one
  body, `named_row`;
- a key held back for a peer's match, a key told again, and an id passed over are said cold where they are branched to;
- a token handed to the session's own liveliness subscribers was laid out in the declaration of every kind and in the
  undeclaration. It is one body.

No value is kept and no order changes. The arms are about 600 bytes, nine or ten lines. The one step of this kind whose lines were
measured gave three tenths of its paper, so three lines are looked for here and twelve if all four bodies closed up. Neither
is the 34, and the step of section 39 gives this scene nothing: its listener is told nothing as it is declared, so no
walk for a verdict runs in it. The step itself is not measured.

## 41. A retraction reads nothing of what a declaration answered: DRX-45

Section 33 gave the walk of an operation's rows (`tell_made`) what its declaration answered, and the answer was read inside
the walk, in the walk's own body. The answer does not change while the walk runs, so the compiler loads and tests its facts once,
ahead of the walk. An operation that only retracts holds no answer. It ran all of that and used none of it.

| `tell_made`, threads, the profile build (f8cef6dbab8f, then 6217813ccf0) | before section 33 | after it |
|---|---:|---:|
| a token undeclared, one session, instructions | 1,153 | 1,482 |
| of them with no source line | 132 | 438 |
| lines run | 45 | 49 |
| two sessions closed, instructions more | | 162 |

The numbers are measured. The instructions with no source line lie in one run of nine lines ahead of the walk's first read of
a row, which is where a load lifted out of a loop is put. That they are the answer's facts is read from the source and from that
place, not from the machine code.

A row that is declared, in an operation whose declaration answered, now has its change written by one body out of the walk
(`MadeSays::say_to`), where the walk holds it. A retraction, and a declaration of an operation that holds no answer, go to the
tables' reader (`say_owed`) as they did before section 33.

What is looked for is the 329 instructions back for a retraction. A declaration pays one call for each row it tells and lays the
answer's code outside the walk's lines; what it keeps of section 33 is not known until it is measured. No value is kept and no
memory changes.

Measured since, the profile build with threads (95905b76d56, then this step), instructions:

| scene | change |
|---|---:|
| a token on a declared key undeclared, one session | -123 |
| a liveliness subscriber on a declared key undeclared, one session | -99 |
| two sessions closed | -85 |
| a subscriber declared, two sessions | -22 |
| a token declared, two sessions | -20 |
| a liveliness subscriber on a declared key declared, one session | -16 |
| a subscriber declared, one session | 0 |
| a token on a declared key declared, one session | +10 |

`tell_made` fell from 1,468 to 1,369 for the liveliness subscriber that goes, where it had been 1,143 before section 33. So the
facts read ahead of the walk were a part of the growth and not all of it.

## 42. A write filter is judged for the first that asks: DRX-46

A publisher's declaration moved the count the write filters' verdicts are kept by, so its let-go judged the new filter and wrote
its word, though nothing had asked for it yet. The reference library reads its filter at the put.

| lines of a publisher's declaration that judge its filter (6217813ccf0, threads, profile build, one declaration, measured) | lines |
|---|---:|
| `write_verdicts_at` | 30 |
| `own_reach` | 7 |
| `keep_words` | 4 |
| what is asked of the peers: `reaches`, `relate`, `write_filter_row_open`, `any_declares` | 19 |

`write_verdicts_at` runs 531 instructions there.

A declaration now writes no word and moves no count, and a filter with no word is one nobody asked about. No state is added: a
word already says whose it is. Four things have it judged:

- its first put, or the question a door asks before it makes a body. A put that may be dropped does not wait for the session to be
  judged in: it finds it free, or goes the general way;
- a program that asks whether the filter holds back;
- any hold that moves what the verdicts are read off, as before: a peer's declaration, an own subscriber, a link;
- the loss of a link, before what the link's peer declared goes. A session that refuses a write no link takes keeps the answer
  of its last link, so the answer has to be there when the link goes.

A matching listener reads the peers itself as it is registered and never read the word.

| scene | what goes | where it goes |
|---|---:|---|
| a publisher declared, nothing else | 60 lines | the first put |
| a publisher and its listener declared | 41 lines | the first put; the listener asks the peers in the same scene, so those 19 lines stay |
| a publisher declared and undeclared, never put | 60 lines, and the clearing of a word | nowhere |
| a peer declares between the declaration and the put | one judging of two | the peer's declaration |
| every put after the first | nothing | the word is read as before |

The first put pays the 531 instructions once, so a declaration and its first put together cost what they did. The step itself is
not measured.

## 43. A retraction is written where the walk holds it: DRX-47

What was left is in two places of the walk, by the same measurement: 140 instructions on the line that takes the answer of the
tables' reader, which were not among its sixteen heaviest lines before, and 136 where the key held beside an entity is
declared, which had been 96.

The change the walk says of a row is a place of its own now, which `MadeSays::say_to` writes. The tables' reader still answered
with a value, so what a retraction says was made in the reader and moved into that place. The reader now writes the place itself
(`say_owed`), from the row to the words of the retraction (`say_gone`), as the walk of what a face is owed had its declarations
written already. `owed_as`, `told_as` and `gone_as` are gone.

The key held beside the entity is three words, written where they lie before and after this step. No cause is known for the 40
instructions that line gained, and nothing is done for it here.

The estimate is up to 140 instructions for each retraction told. The step itself is not measured.

### The two frames above a client's telling

A client tells a declaration while it decides, as its one link's refusal is the declaration's answer, so everything the
declaration and the walk keep on the stack stands under the send. In the single-thread profile the walk (`tell_made`) was
720 bytes and the declaration (`declare_row`) 688, read off an image built before this section's changes. Neither held them
for the send itself: the walk held what the tables read a row through, and the declaration held each thing its decision
leaves behind twice over, once for itself and once as an address the decision was handed.

* What a row is read through leaves the stack before its change is sent: `say_owed` and `key_gone` are calls that return.
* What the decision leaves the call is one place (`DeclareLeft`), handed by one address.
* What the rows are told as was kept again for a liveliness subscriber that asks behind its history. The rows an
  operation tells hold it already (`Made`), so the call lends that place to its decision (`planned_in`) and reads it there.

Measured after the change, in the single-thread profile (c5310788f09, beside 48d2d6edd08 without this section): `tell_made`
448 bytes where it was 768, `declare_row` 688 where it was 736. The scene of a second watch no longer reaches its deepest
stack there. The images the size steps are built for tell each change as it is made and hold no `tell_made`.

## 44. The watches ask one word: DRX-49

Telling a declaration to the program's own watch costs 88 lines beside the reference library's 19 (744085ba613, threads, the
profile build, one session, measured). Read in the source, one event took a lock ten times and walked the watches five times,
and a session with no watch took the watches' lock four times for each record:

| asked by | what for | lock |
|---|---|---|
| `hear_link`, `heard_all` | is a watch declared; whose link is dispatched | the watches', twice |
| `heard` | which rows the event reaches | the watches' |
| `owes`, `tell`, `goes_on` | is anything owed; may this caller hand it out | the watches', three times |
| `live` | the faces a catch-up reads, taken for every event | the session's |
| `next_call` | the first row reached | the watches' |
| `hand` | the sink out of its row, and back | the row's, twice |

What is kept is one body for each. A word (`Marks`) says whether a watch is declared, whether one is owed anything, whether a call
is out, and whether its watch went meanwhile. It is written under the watches' lock, but for the end of a call, which is one
step on it. So:

- a record of a session with no watch reads the word and takes no lock of the watches';
- the call is claimed where its row is found, under the one lock the hand-out takes for an event, and its end lets the claim go
  and reads what was owed meanwhile. `tell`, `goes_on`, `Telling` and the flag they kept are gone;
- the sink is called where its row holds it, so the row's own lock, its two marks and the count of its holds are gone;
- the event is handed where the room holds it, so the copy on the hand-out's stack is gone. The place a call reads takes no
  event until it ended, and the room keeps its two places: a message makes one event at most, which finds the other;
- the losses and the catch-ups lie in a body of their own, the one that takes the session's lock.

While a call is out on one thread, another thread's reads find one place of the room free where they found two: the second
message such a reader takes in that time is told as a loss, where it was the third.

The room and what it is owed lie in the crate that owns the watches' facts (`HeardRoom`, `wz-session-core`), which holds the two
rules a call without a lock rests on: a place that is read takes no event, and an event makes way once no row is left for it. The
engine keeps the watches' rows alone.

A row is smaller by its lock and its count. The step itself is not measured.

## 46. A row is taken out by the body that finds it: DRX-54

A peer's retraction takes a row out of its table by its id. The reference library's is one walk of a list and one unlink. Here it
was five bodies, measured in the retraction of a token on the session that hears it, two rows of two tables:

| body | da8726c649a, threads | fdf4ea7724de, one thread |
|---|---:|---:|
| `take_lent_id` | 114 | 144 |
| `place_of_id` | 78 | 79 |
| `detach` | 90 | 123 |
| `walk_on` | 59 | 76 |
| `ChainSlots::release` | 54 | 58 |
| instructions | 395 | 480 |

What is kept is `take_lent_id`, with the find and the unlink written into it:

- the first row, its run and the table's count are read once for both;
- the item is read where it lay. The slot's link lies apart from the row, so giving the slot back writes nothing of the item, and
  no slot is taken between that and the read, which are one call apart under the session's lock. It was copied out by its bytes
  before the unlink, and moved again to the caller;
- the unlink is one text (`unlink`), which `detach`, the body of a walk that lets go of rows, is written with too. The part for a
  table whose rows hang in a tree is one cold body (`unhang`);
- a pool whose last row goes is made anew with nothing put on its free list: the list was written and then thrown away.

One declaration does not become one row. A token whose key goes as an id is two declarations on the wire, each with a retraction
of its own that names its own id, and a peer may use the key's id for other messages. zenoh-pico keeps two tables for them too.

The estimate is 90 to 125 instructions for the two rows and 3 to 4 lines. The step itself is not measured.

## 47. A bind reads the first row once: DRX-51

The bind of a row runs `RemoteDeclPeer::bind` and `bind_lent_place`, 6 and 10 lines in the single-thread build (fdf4ea7724de,
measured). The table's first row was read to find the id and read again, after the slot was taken, to tell whether the new row
makes the run one longer. That is told before the take now, from what the find read. The row hung in a tree and the key the rows
cannot keep are bodies of their own, which no declaration of the scenes runs.

This is the first part of the step. The key's search and its block's are left to the step that gives the key arena its index. The
estimate of this part is 2 to 3 lines and 10 to 20 instructions; it is not measured.

## 48. The arms no declaration runs lie apart: DRX-55

Measured in the single-thread build (fdf4ea7724de, a token declared on a session with no liveliness subscriber, one order of the
sections): the bytes of the two bodies that ran, and the code lines they touched.

| body | bytes | ran | lines touched | lines, were the bytes that ran together |
|---|---:|---:|---:|---:|
| `DirectSink::declare` | 3,636 | 940 | 24 | 15 |
| `lend_token` | 1,580 | 536 | 13 | 9 |

Four lines of the first are touched for 2 to 7 bytes and six for 16 to 22. What lay between is taken out of the way:

- marked cold: the peer named to a declaration watch, a Final that ends a snapshot, a token that answers a get, the history told to
  a standing liveliness subscriber, a face the table does not hold, the refusals of a key and of a row, a peer first seen to answer
  Interests, a key declared under another, and a group's member's rows;
- a body of its own: the news of a token some row stands to hear (`TokenNews::hold`), one copy for each reading of a token before;
  and what a frame's end does where the frame put an answer off, whose two questions alone are asked at every end;
- a key declared by a link's one peer asks for no row of the alias table, as only a group's member is held to a bound of its own.

The most this can give is 13 lines. Of the arms moved out before, about three tenths showed in the measure, so the estimate is 4
lines. No instruction is taken away but the call at a frame's end. The step itself is not measured.

## 49. Every run of a table's rows is counted: DRX-56

A peer's ids count up and a pool hands its slots out in order, so a table's rows were found by counting, but only from its first
row. A peer that keeps one declaration and makes and ends others counts its ids on: the rows after the one that stays were a run
nothing noted, and each bind and each take walked them one by one. Measured in the threads build (fdf4ea7724de, one order of the
sections, one operation):

| case | `walk_on`, instructions | calls | lines |
|---|---:|---:|---:|
| a token declared by its key's id | 145 | 2 | 4 |
| a token's retraction | 76 | 1 | 4 |
| a filter's declaration on a key of its own | 69 | 1 | 4 |

The case beside the last whose table is one run calls no walk, which is most of what lies between the two.

The word a run is noted in lies in every slot, so the first row of each run notes it now and nothing is added to a slot, a table
or a pool. A find is one loop with a step for each run (`RawRows::locate`); the walk of the rows (`walk_on`, `walk_past`,
`place_of_id`) is gone, and the way down a tree is a cold body (`down`). A row taken out of a run leaves two.

The estimate is one step of about 16 to 20 instructions in place of each walk: 49 to 53 in the last case, 105 to 113 in the
first, 56 to 60 in the retraction. The step itself is not measured.

## 50. A token lends our own key space where it names it: DRX-57

The other planes of a declaration ask whether the record names its key by an id of our space before they lend it. A token's
reading lent it always. In the same measure the two bodies that lend it
(`SlotMap::lend_ref` 26 and `SpanCols::place` 20, two calls each) ran in the token's two cases and in no other. A build that
shares key ids was still lent the rows with the dictionary beside them, whatever the key named, so this step takes nothing away
there: that is the next section's.

## 51. A declaration reads only the spaces it names: DRX-58

The two bodies of a token's and a key's declaration ran 1,476 bytes for the pair of them (fdf4ea7724de, one thread, one order of
the sections). Read line by line, part of that is one answer asked again:

| work | bytes that ran | instructions |
|---|---:|---:|
| our rows lent to the planes that read none, and to a token that names its peer's space | about 103 | 20, and 46 in the bodies called |
| the pair of spaces made before a key declared whole is found to need none | 48 | 5 |
| whether the key is under an id, asked by the host and by the resolver | 24 | 7 |
| whether the record is a token, asked again by the entry its caller took it for | 13 to 25 | 4 to 6 |

Our rows are lent now for a key named by an id of ours alone, and the dictionary of shared ids beside any key
(`SubscriberPeer::mapping_spaces_of`). A key declared whole is bound off its wireexpr (`spelt_out`). A token its caller took goes
to the other planes by an entry of its own (`dispatch_taken_token`), and a requester side that holds no pending get asks for no
pair.

The estimate is 36 to 38 instructions in the two bodies and the 46 of the bodies called; it is not measured. A retraction by id
is asked nothing here and gains the lend alone.

## 52. A key's declaration has an entry of its own: DRX-59

A key declared or undeclared binds or unbinds one alias of its peer. It ran through the entry of every other declaration, which
also tells the declaration watches whose frame is read, counts the write a filter would read, looks for the end of a snapshot's
leg and of the peer's first declarations, and asks whether the rows refused it. None of those reads a key's record: no plane is
handed one, and no watch is told of one.

The reading of a key declaration, body by body (fdf4ea7724de, one thread, one order of the sections, 66 lines in all), puts 19
lines and 144 instructions in the shared entry. The key's own entry (`ControlParts::dispatch_key_declare`,
`SlotObserverOf::dispatch_key_declare`) finds the face, binds the alias and learns whether the peer answers Interests. The
shared entry no longer asks whether the record is a key's.

The estimate is 9 to 12 lines and 40 to 55 instructions for a key's declaration; it is not measured. The body is new beside the
shared one, so an image that reads declarations grows by what of it the shared entry does not give back.

## 53. A text no block may keep is walked for in none: DRX-60

The arena keeps a text once, so a key declared is looked for among the blocks held before a block is made for it. A peer that
declares names a key it has not named before, and the walk reads every block to find none. zenoh-pico looks for no text and keeps
one copy for each declaration; the one block a text has here is what an alias, a row and our own keys share.

The reading of a key declaration (fdf4ea7724de, one thread, one order of the sections) puts 8 lines and 153 instructions in the
walk and its compares.

Each text a block is made of now leaves one of 31 marks, made of its length and last four bytes, and a text whose mark is not
set is in no block. A mark set is walked for as before. The marks lie in the word that held the far area's flag alone, so no
session grows by them; a build whose arenas are of near blocks alone has no such word and walks as before. A block given back
leaves its mark, so a walk that found nothing makes the marks of a small arena again.

The estimate is 6 to 7 lines and 110 to 135 instructions for a key no block keeps, and 10 more instructions for one a block
keeps; it is not measured.

## 54. A table given back unlinks no row: DRX-61

A table was given back by the walk that keeps some of its rows and lets go of the rest, asked to keep none. Each row was
unlinked from those after it, its run cut in two and its tree mended, for a table that is empty a moment later. In the images
that hold a peer's declarations that walk had no other user: the bodies `RawRows::retain` (233 bytes), `RawRows::detach` (423)
and the jump to them (5) stood for it alone.

A table is now of no row from the start, and each row is given back once the next is known; a table whose rows hang in a tree
gives back the last under each first, so nothing it goes on from was given back. The walk that keeps some rows stays in the
source for the tables whose owners filter them, and leaves the images whose owners do not.

A walk that finds a text in no near block asks nothing of the far blocks where none was laid.

The estimate is 490 to 530 bytes in the images of a peer's tables and none in the image without them, against the 160 to 352
bytes the doors and the named finds of sections 48 to 52 added; it is not measured.

## 55. A new block's rare arms lie past its run: DRX-62

The run list of 6223d1bba190 (one thread, defaults, a peer's second declaration of a key) has `KeySpace::block` run 85
instructions once, 286 bytes of its 542, over eight lines of code. Between the pieces that ran lay the arms that did not:

| arm | bytes stepped over |
|---|--:|
| no bytes to keep, and a length no block holds | 78 |
| the walk of the freed blocks | 66 |
| no room, and the far blocks | 28 |

None of these is taken by a declaration of a new text in a session whose freed blocks were none. They are marked as the rare
side, so the run lies together. Nothing else of the body moves: `ChainSlots::take` steps over 74 bytes, but its two arms are
the first slot of a place and a used one, and a session takes both.

The estimate is 2 to 3 lines and no instruction; it is not measured.

## 56. A passed Interest is read by a body of its own: DRX-63

A session that answers no peer's Interest reads one and drops it. The run list of the same tree has the read of an Interest
run 117 instructions, 536 bytes over 14 lines, of a body made for one that is handed on:

| part of the run | instructions | bytes |
|---|--:|--:|
| whether the consumer passes it | 11 | 44 |
| the view's fields moved to where it is lent from, twice | 21 | 159 |
| the frame begun and ended, its error's arm stepped over | 17 | 90 |
| the read itself | 48 | 180 |
| the frame of the body | 20 | 63 |

The question is asked where the record's kind is, and a passed one is read by a body that makes no view to lend. It is one
body for every consumer. The error a frame is refused with is named by the body that names it for the other reads
(`ChainAdmission::admitted`), out of both reads' run.

One body for a Declare's and an Interest's read was weighed too: the two share the frame of the body, its begin and its end,
3 to 4 lines, and would share one stack frame that holds the larger view for either. It is not taken.

The estimate is 4 to 8 lines and 25 to 40 instructions where a passed Interest arrives. An image whose session answers
Interests and may pass them holds one more body, 200 to 420 bytes; one that passes them all holds a shorter body than before.
None of it is measured.

## 57. A plain way is made with no level read: DRX-64

A session's own declaration is a cell of its own, and its largest body is `SessionTables::write_row`, the one write of every
row. The run of a publisher and its matching listener (744085ba613, threads, the named profile) ran 2,442 bytes of it:

| part | bytes |
|---|--:|
| the rows written, a filter's 276 and a listener's 326 | 602 |
| the body's own lines | 464 |
| admission, the slot and the bounds | 330 |
| options and results told apart | 290 |
| the filter's plain way | 226 |
| the kind of the listener, told three times | 126 |

The plain way was asked of the levels its word holds: the word was unpacked to levels, the levels packed to a word again, and
the facts of a Put made of it, to learn whether any come of it. A build that sends plain Puts sends one of every levels word,
and a build that sends none sends none, so the answer is the build's. It is written so, and a test reads every word.

The estimate is 4 lines and 25 to 35 instructions of each declaration of a publisher or a querier, and 200 bytes less in an
image with an allocator; it is not measured.

## 58. What the last steps left in the images, and the first of it paid: DRX-71

The steps from 48 to 52 were measured as they landed, at 400fc1c579b against c9f8848a74f: 96 bytes in the client's image, 608
and 704 in the two with a peer's tables, 672 in the shared library, and no RAM. It is owed at the replacement's finish. By the
symbols of the image of 375,942 bytes (`pdef`):

| body | bytes | why it is there |
|---|--:|---|
| `RawRows::take_lent_id` | +489 | a row found and taken in one body, the unlink written into it |
| `RawRows::detach` | -512 | the same unlink, whose find went |
| `RawRows::unhang` | +456 | the tree's half of the unlink, called from both, once written into one |
| `RawRows::row_past` | +189 | the runs counted by the one loop a bind and a take are written with |

The step of section 54 took `retain` and `detach` out of that image, 652 bytes, since a table given back was all that called
them there. What took their place, `RawRows::clear`, is 739 bytes: the head was written back after each row, so that the count
of the rows left was read from it, and emptied again before the next drop. The rows left are now counted beside the head, which
names no row from the start to the end, so a drop that panics finds the table empty and leaks the rows after it, as before.

The estimate is 150 to 350 bytes less in an image with a peer's tables; none of it is measured.

## 59. A listener's kind is stated, and a door's rare arms lie behind it: DRX-65, DRX-67

The run of section 57 told the kind of a listener three times in `SessionTables::write_row`, 126 bytes: once for its bound, once
for the row and its counts, and once behind `DeclaredTable::of_listener`. The declaration knows the kind before it asks, as its
order holds it beside the callback, so the row is handed it (DRX-65) and the callback is asked for nothing but its id.

The door ran 32 lines for 1,374 bytes, which would lie in 22. What lay among them unrun, by the same run:

| what lay unrun | bytes |
|---|--:|
| the background door's hold of its session, and the end of a door with no block | 103 |
| a declaration that writes its own handle | 55 |
| a publisher's stated room and listeners | 82 |
| the refusals of the set, the node, the session and the key | 124 |
| the second weak hold of the session, for the other kind of block | 32 |

They are marked rare (DRX-67), and the weak hold is taken once, before the two kinds of block part. The handle is written by
one body of the door and of an entity declared into a session its open prepared, whose three refusals are marked too. That is
what is left of the plan for that body: the engine's half already lies in it since its ask is one.

The estimate is 1 line of `write_row` and 2 to 4 of the door, 15 to 30 instructions, and 1 to 2 lines of each entity an open
declares; no bytes, or 100 less. None of it is measured.

## 60. A row of the tree is stood in for by a link: DRX-72

A row taken out of a tree of rows was replaced by the last row under it: its item was moved into the place, its own row given
back. The move swapped the two rows' bytes whatever the kind's size, and every caller was told which of the two rows had gone.
The last row under one that goes is now linked in its place, and the row that goes is the one given back. No item moves, so a
value lies where it was put for as long as its table holds it, in a tree as in a run. A test reads the place of each of 40
values as the others go in forty orders.

`RawRows::unhang` was 456 bytes and `RawRows::take_lent_id` 734 (section 58). The estimate is 120 to 420 bytes less in an
image with a peer's tables; none of it is measured.

## 61. A key that comes and goes is walked for in no block: DRX-73, DRX-74 and DRX-75

At a6d260ba69e a received key's declaration ran 72 instructions more than before DRX-60 (one thread, the default settings). By
the bodies:

| body | instructions | lines |
|---|--:|--:|
| `KeySpace::kept` | 15 | 2 |
| `KeySpace::walked` | 136 | 7 |
| `KeySpace::mark_again` | 125 | 4 |
| `KeySpace::block` | 96 | 8 |

The arena marked the texts its blocks may keep, one bit for each class of them, and no bit was taken back as a key went. A
walk that found none made every mark again, by a second walk. Where a peer declares one key, takes it back and declares it
again, each declaration found the mark of the last, walked, and made the marks again for a next that never read them.

The bits are now counts, ten of three bits in the same word: a block of a text counts one more of its class as it is made, one
fewer as it goes. A class of none is walked for in no block, at once after its last key went. A count of seven says seven or
more from then on and is counted off by none, which costs that class the walk and nothing else. `mark_again` is gone, and
with it the bound on the arena it was made in. An arena with no far block makes no call for one.

`KeySpace::block` tried the free blocks, the bump area and the far blocks in one body, 11 lines of which 8 ran. A block at the
bump area of an arena with no free one, which is nearly each a session's peer declares, is now one run of code, and the rest
is a body of its own. So are the questions asked of a Push in the walk of records of other kinds, and the arms of a slot's
taking that add a slot or refuse.

The estimate, of lines and instructions of a received declaration:

| cell | form | at a6d260ba69e | the walks and marks | the block | left (E) | the reference |
|---|---|--:|--:|--:|--:|--:|
| a key, session 2, instructions | threads, default | 3,967 | -245 | -15 | 3,707 | 3,787 |
| a key, session 2, instructions | one thread, default | 3,629 | -245 | -15 | 3,369 | 4,420 |
| a key, session 2, lines | one thread, default | 296 | -11 | -3 | 282 | 274 |
| a key, session 2, lines | threads, default | 323 | -11 | -3 | 309 | 302 |
| a token, session 2, lines | one thread, the named profile | 317 | -11 | -3 | 303 | 294 |
| a token, session 2, lines | threads, the named profile | 336 | -11 | -1 | 324 | 305 |

The instructions win in every form by it. Four cells of lines are 7 to 19 short, and DRX-65 and DRX-67 do not pay for them:
they act on a session's own declarations. None of the last three columns is measured.

## 62. A declaration that moved nothing lets the session go as a read: DRX-76

A received declaration ends its hold of the session by asking what the hold may have left owing. The questions are of what
another record moves. Per one received declaration, at 13f79710afe:

| what the end asks | lines | instructions, one thread | the reference |
|---|--:|--:|---|
| the ended gets, called as a body (`end_held`) | 2 | 12 | none |
| the queue of the ended gets (`take_ended_gets`) | 2 | 14 | none |
| the due and the verdicts, as the lock is let go of | 5 | 37 | an unlock |
| the matching listeners (`tell_matching`) | 2 | 17 | none |
| the sum | 11 | 80 | |

Both columns are counted in the run lists of that commit. With threads the default settings run 9 lines and 61 instructions of
it.

Each dispatch of a Declare now answers one `DeclareCame`, whether it moved what the end reads and whether the rows refused it.
A subscriber or a queryable moves it, as do a token that reaches a get, a DeclFinal that ends one, and a gateway heard of. A
key declared or taken back moves nothing but for the first word that the peer answers Interests. A hold under which nothing
moved is let go of as a read's is. A take of many declarations under one hold is quiet only while each of them was, and
anything else done under the hold ends that.

The estimate, of lines, before the 0.7 a merge is discounted by: -10 to -11 with one thread, -7 to -9 with threads. The answer
handed back costs 1 to 2 of them, which is within the range. None of it is measured.

## 63. A publisher reserves its room at its own door: DRX-77

DRX-65 took the arm that reserves a publisher's metadata and listeners out of the body every declaration shares, and by it a
publisher's declaration of the default settings grew by 31 instructions with one thread, by the bodies:

| body | instructions |
|---|--:|
| the arm apart (`door::declare_entity::{closure#2}`) | +124 |
| `publisher_record::Record::reserve` | +17 |
| `door::declare_stated` | -99 |
| `SessionTables::write_row` | -10 |
| `declare_matching` | -1 |

The arm is no seldom one to a publisher that states a room, and no other declaration has one. So the door that states it,
`zext_declare_publisher`, now reserves it once the declaration stands: `PublisherStated` is gone, the shared body asks nothing
of a room, and a build with no such door keeps no byte of it. A room the session has not left takes the publisher back as it
came, with the code it answered before and the block null.

The estimate is -20 to -31 instructions of a publisher's declaration, and at most -6 of a subscriber's or a queryable's, which
no longer test for the arm. None of it is measured.

## 64. What no steady declaration runs lies behind what each one does: DRX-78

The bodies that receive a Declare lay their seldom arms between the ones each declaration runs, so the lines it touches hold
bytes it never executes. Counted in the run lists of 9e288b18afa, a token of session 2 with threads and the named profile
runs 313 lines of code. That count is of one placement and is not the one a cell is judged by, which is the lines missed over
twenty link orders. By that one, at 873473b2c006, a received declaration loses in these cells (M):

| cell, session 2 | lines behind |
|---|--:|
| `decl/tkl`, one thread, named profile | 11.7 |
| `decl/wtl`, default, threads and one thread | 27.0, 33.7 |
| `decl/wat`, default, threads and one thread | 35.6, 41.1 |
| `undecl/tkl`, default, threads and one thread | 14.7, 33.6 |

The arms are marked cold where they stand, and no body is made for them: a declaration that ends an answer
(`end_declare`), a watch that owes its verdict, a named Interest's token, the finals of a Declare that ends a get, a walk
that lends nothing, the takes of a stopped, a lone and a group's sender, and the forgetting of the names a Push alone keeps.
A Declare is asked whether it is a DeclFinal before its interest is read, as most are none.

The estimate is -3 to -6 lines of a received declaration and no instruction. Not measured: asked for.

## 65. A step lays its refusals off its line: DRX-79

A program's step passes one door (`zext_session_step`, the engine's step and the read it makes), and every cell of a build
with threads passes it twice an operation: once with nothing to read, which ends at the door, and once that reads. The second
passes nearly every line of the first, so a line saved at the door is saved once and an instruction twice.

| body, a token of session 2 with threads and the named profile, at 9e288b18afa | lines | instructions | bytes run |
|---|--:|--:|--:|
| `zext_session_step` | 14 | 276 | 582 |
| `delivers_here` | 2 | 14 | 37 |
| `read_direct` | 4 | 50 | 168 |
| `ReaderSeat::sit` | 1 | 17 | 47 |

- The refusals of a step, and the calls another thread left due on the program's transport, are marked cold.
- A read asks whether its thread delivers by the word it read for the transmit hold, and calls no body for it. The walk of
  those who deliver beside the owner, their places and their list, is one body out of line.

The estimate is -2 to -4 lines and -8 instructions of an operation that reads, in a build with threads. Not measured: asked
for.

The two steps together, against the main they stand on (8f1bb059b0, measured): ship -96, nostd 0, pdef -112 and api -112
bytes of code, and no RAM.

## 66. A step reads its thread's word once: DRX-80

With threads, a step that reads asked the platform for its thread's word at the door that refuses another thread, at the hold
of the links, and at the seat it sits in. It is one word for all of the call.

- The door hands the word it refused no one by to the engine's step (`step_reported_by`), and the read sits by it
  (`ReaderSeat::sit_as`). Any other caller hands none, and the read asks for it as before.
- The end of a pass flushes the log's sink only where this library installed one (`diag::install`): most processes have none,
  and each pass called the facade's empty logger. A logger the program gives the facade itself is flushed by the program.

The estimate is -16 to -24 instructions and -1 to -1.5 lines of an operation that reads, in a build with threads. Not
measured: asked for.

## 67. A declaration asks what a match needs in one place: DRX-82

`SessionTables::declare` grew by 36 to 66 bytes run and 2.25 to 3.00 lines from 13f79710afe to da9076a520e (M, `decl/wtl`
session 1). It asked whether the session holds keys back for a peer's match at four places, and looked at the caller's row as
a second row where it is the entity's own.

- What a match needs of the rows is asked behind one question, past the row's write.
- The caller's row is read only where it is a row beside the entity's, so no step below compares the two again.

The estimate is -1.3 to -2.4 lines by the bytes no longer run, and to -3 more by the arms that lay between those that are. Not
measured: asked for.

Steps 80 and 82 together, over the two steps before them (measured): ship -172, nostd -128, pdef -160 and api -128 bytes of
code, and no RAM.
