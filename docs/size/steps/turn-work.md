# A turn runs only what has work (replacement ST-RX3)

Status: 2026-12-24, replacement **ST-RX3** (`deploy/size-steps/register/ST-RX3.toml`). Its steps ST-RX3-1 to ST-RX3-3
are on their branch; section 5 says what each took and what is open. Sections 1 and 2 are the design they were written
by, and section 2 says where the code took another way.
Kind: a structural replacement, judged at its completion (section 6).
Figures are **M** for a count of a run, **R** read from the source on `st-rx-door` 9e1b333940e, **E** estimated.
The bodies the questions stand in (`turn_marked`, `row_turn`) and the taking of rare branches out of them are
`rx-session.md`'s (rxs-O, rxs-U); this note owns the marks: who sets each, who clears it, and what a turn reads.

## 0. The cell

Receiving loses on first-level cache misses in 62 of the family's cells, 31 in each form, by 1.05 to 1.9 times, on
code lines and not on data **M** (`aa2dd155ce0`): with threads 8 B misses 248 code lines against 224, with an encoding
287 against 229, with an attachment 423 against 306; the build of one thread 211 against 199, 250 against 207, 408
against 283. The lines are about 60% full in both libraries **M**, so what is paid is distinct code passed.

One cause is code that runs at every turn whatever the message is. A turn that finds one Put asks the row, the link and
the session some twenty times whether something else is owed, and the answer is no each time.

## 1. What a marked turn asks, and who could have said

Instructions are of one 8 B Put received in the program's transport with threads, by inlined call chain **M**
(`22299b8a538`; 5,037 in all). A code byte is counted at 4.08 an instruction, the run's mean **M**. Since then rxs-O and
rxs-U took part of it, so the sums are counted anew on the sha the code is written on.

### 1.1 The row's step (`walk` in `row_turn`, 256 instructions, 1,378 B on 36 lines)

| # | asked, every turn | instr | about B | set by, on which thread | cleared by | kept, as counted, in |
|---|---|---:|---:|---|---|---|
| 1 | a refused Request's Final is kept | \ | | the row's read (`keep_refused`) | the sender of the row's answers, with its last (`pop_refused`) | `OwesMark`, `FINAL` |
| 2 | a reply is held for want of room | 11 | 45 | any thread that answers, under the store's lock (`hold`) | the sender, with the row's last, under that lock | `OwesMark`, `REPLIES` |
| 3 | changes of the declarations are owed | / | | any thread, under the session's lock (`note_owing`) | the same writer, once written | `OwesMark`, `TOLD` |
| 4 | a Final is left in its query's row | | | whoever left it (`mark_row`) | the sender, before it reads the rows (`take_row`) | `OwesMark`, `ROW` |
| 5 | Requests are kept undispatched | | | the row's read (`keep_requests`) | the row's read (`kept_none`) | `OwesMark`, `KEPT` |
| 6 | any row owes answers, asked twice | 3 | 12 | with 1, 2 and 4 | with them | `OwedAnswers::owing` |
| 7 | a wait for room began, asked twice | 6 | 24 | the row's read (`mark_owed`) | the row's read (`end_owed_wait`) | `owed_since_us` |
| 8 | the rest of an Interest's answer is owed, asked twice | 7 | 29 | the row's read, as its answer finds no room | the row's read, as the last part is written | `OwedAnswers::head` of `replay.rs` |
| 9 | the router does not read the row | 2 | 8 | the row's read, after a walk (`gate_face`) | the thread that carries the router's turn (`ungate`) | `gated` |
| 10 | the link was asked to end, or its pump ended | 5 | 20 | any thread (`DirectEnd::abort`); the row's read (`walk`) | the placing of the next link (`EndFlags::ready`) | `EndFlags` |
| 11 | the placing of the link was left to its place | 3 | 12 | the row's read (`leave_to_place`) | the look that places it (`take_placing`) | `LeftWord` |
| 12 | a request from outside the link's loop stands, asked twice | 9 | 37 | any thread (`OutOfBand::raise`) | the link's service (`OutOfBand::take`) | `OutOfBand::any` |
| 13 | the link's due is to be read anew, and the link is established | 13 | 53 | any thread (`DueWord::rearm`) | the row's read, as it reads the deadlines (`DueWord::hold`) | the row's due word |
| 14 | what the link is (established, its Close, its peer's Close, its node), read off its session and told | 80 | 326 | the row's read: the step of the link's machine | the same | the session's own words, then `SiteFacts::read` |
| 15 | the link owes its stack a write | 16 | 65 | a send on any thread; the row's read | the writer that drained it, by the count it began at | `SiteFacts::written`, `drained` |
| 16 | input was sorted for the link by another's read | 4 | 16 | the other link's read (`tell_sorted`) | the row's read (`take_sorted`) | `SiteFacts::sorted` |
| 17 | a chain of fragments is past its deadline, or gave a buffer back | in 18 | | the row's read, as it stages | the row's read, as the chain ends | the row's Router |
| 18 | the branches that put these answers together | 60 | 245 | | | |
| 19 | the frame, the call of the link's read, the look asked for | 37 | 151 | | | |

Rows 1 to 5 share one word already and one load. Every other row is a word of its own or a walk to one.

### 1.2 The step's door (`stands_quiet`, asked by both steps of a message)

| # | asked of each row | instr a message | set by | cleared by |
|---|---|---:|---|---|
| 20 | the row's face is turned | 12 | the seat | the seat |
| 21 | a write is owed (15) | 6 | as 15 | as 15 |
| 22 | the link was asked to end (10) | 2 **R** | as 10 | as 10 |
| 23 | the due word (13), under the fact that the link is established (14) | 38 | as 13 | as 13 |

### 1.3 After the turn (`turn_marked`)

| # | asked of the row turned | instr | what it is |
|---|---|---:|---|
| 24 | whether the row waits on anything but input (`look_row`, `look_unwaited`) | 31 | 9, 10, 11 and 15 again, and the facts 14 just told |
| 25 | the row's three dues | 24 | 13 again, the pump's and the life's |

## 2. The form

Work is made at one place and done at one place. The maker writes what is to be done, then marks it; the turn reads
marks and nothing else, and what a mark says is done where it is found. There are four marks, and each is a word that
stands today:

| mark | says | words it takes in |
|---|---|---|
| the stack's ready word | which links hold input | none new |
| the row's work word: `OwesMark`, widened | everything a row owes that its link's session does not know of | 1 to 5, 7 to 11, 17 |
| the row's due word | the link's session has something to do or to tell, now or at an instant | 12, 13, 14 |
| the session's due word and `Stirred` | the session's own work; a due of a row was moved | none new |

**The row's work word.** New bits: `ANSWER` (8), `WAITS` (7), `CHAINS` (17), `GATED` (9), `ENDED` and `ASKED` (10),
`PLACING` (11). A turn reads the word once before the link's read and once after it. A word with none of the bits set, as
most are, is one load and one branch. The door reads it once for a row, in place of 21's neighbour 22.
What it deletes: `gated`, both words of `EndFlags`, `Left::Placing`, the two asks of `owing_any` around a walk (a row
that owes is owed its own turn, which its bit says, and it sends its own), `end_owed_wait` where no wait began,
`resume_answer_owed` where no answer is owed.
As built, the walk reads the word once before the link's read and once after it, and one test of the bits it serves
(`Debts::serves`) covers them all. A wait keeps its instant in `owed_since_us`; the bit alone says that one began.

**The row's due word.** It has the protocol already: a re-arm written while the deadlines are read has them read again
(`DueWord::begin_read`, `rearm`, `hold`). Two kinds of work join it:

- A request from outside (12) is a duty due now: `OutOfBand::raise` re-arms the due of the link it is made on, and
  `LinkSession::due_ms` answers now while a request stands. The two asks of `owes_out_of_band` go. A transport deleted on
  another link is owed to each link of the session (`transport-multilink`): that build keeps the question, for no link
  knows the others' words.
- A move of the link's session (14). A step of the link's machine that leaves it in another state re-arms the due today
  already, after everything the step wrote (`wz_session_core::drive::step_session`) **R**: the phase, the Close staged, the
  cause of the end and the node are all written inside such a step. So a due word that is not to be read anew says the link
  is what its facts told, and the facts are read off the session (80) only where the turn finds the word re-armed, the work
  word names a wait, or what the link holds is not what the facts say. No setter gains a write for it. The one thing to
  hold: a reading of the deadlines inside the link's service takes the re-arm (`DueWord::hold`), so the service answers
  that it took one, and the turn tells the facts for it. A face of a group has no such machine and tells as now.

As built, the service answers nothing new. The machine of a link is stepped by the walk of its row and by nothing else, and
a walk that found the due re-armed tells the whole facts at its end. So the one reader that can take a re-arm outside a
walk, the wait that reads the word to sleep by it, takes none that a change of the machine wrote. A turn whose due word
stands, whose work word names nothing and whose facts hold a standing link leaves the facts as told; a build with debug
assertions reads the session there and compares. A request from outside stands in the due word until it is taken:
`TransportTimers::read_due` keeps the word to be read anew while one does.

**What stays a word of its own**, with the reason:

- 15. Two writers drain the link at once, a send and the read, and the counts say which writes a drain reached. One bit
  would have to be written under the hold of the link's send half, which is the transport's to change. It is read at the
  door and told after the read, as now.
- 16. It is taken before the link is read and is told by a thread that holds nothing of the row, into the facts' own
  words. It is 4 instructions, and only in a build that shares a port's socket.
- 6 as a count: `send_owed_places` finds the rows by it at a look and at the pass of a room that came.

## 3. Marks and what may interleave

A mark is one of four kinds, and the kind says its rule.

| kind | bits | the maker | who clears it |
|---|---|---|---|
| a debt | `ROW`, `KEPT`, `ANSWER`, `CHAINS`, `PLACING`, `ASKED` | writes the work, then sets the bit, whatever the word holds: one exchange (`AcqRel`) | clears the bit **before** it reads the work, one exchange, and sets it again for what it leaves |
| a debt under its maker's lock | `REPLIES` (the store's), `TOLD` (the session's) | the same, with the lock held | clears it after the work, with the same lock held |
| a debt whose work is in the word | `FINAL`: the ring's head and tail | one exchange writes both | one exchange takes both (`pop_refused`) |
| a state | `GATED`, `WAITS`, `ENDED` | sets it as the state begins | clears it as the state ends; a state whose end may come before its begin is written is asked again after the set |

The five ways a mark could be lost, each with the test that searches every order of the two threads
(`wz_host_sync::model::check`) and the control in which the rule is broken and the search finds the loss
(`mod searches` of `crates/wz-capi-coop/src/engine/owed.rs`, ST-RX3a). What the marks tell is written and read there with
no order of its own, so the marks alone carry it:

| interleaving | the rule | test | control |
|---|---|---|---|
| the maker marks while the doer clears | the clear comes before the read of the work | a debt marked beside its doer is done by it or by the next turn | a doer that clears after it read the work |
| the maker finds the bit set and leaves the word alone | the maker's exchange is made whatever the word holds | the same, two debts of one bit | a maker that sets the bit only where it is clear |
| the work is made after the turn read the word and before it ends | the turn reads the word after its read too; what comes after that stands for the door | a debt made beside a turn is found by that turn or the next door | a door that keeps a look without reading the word |
| a request is raised while the deadlines are read | the re-arm takes `DUE_READING` away, so `hold` holds nothing; a raise before it is read by `due_ms` | a request raised beside a reading of the due is due at once after it | a raise that re-arms before it writes the request |
| the router lets a row go as the read marks it gated | `gate_face` asks the gate again after it set the bit, as now | a row gated beside its gate's end is read again | a `gate_face` that does not ask again |

A debt marked beside the maker's wake: the wake comes after the mark, as every wake does now, so a read that sleeps is
ended after the word can be read. No wake moves.

`ROW` is set today only where the word read first says it is clear (`mark_row`), the second row's broken form. It stands
there because the rows are written and read under one lock (`QueryPlane::with_holds`): a sender that read them before the
Final was left took the bit before that lock, so the maker that comes after it reads the bit clear **R**. No new bit
has such a lock over its work, so each is set by the exchange alone, and `ROW` keeps its form with this reason written at
it: with the lock the search finds no loss, and without it, it does.

## 4. Data

The new bits take no room. The word holds, from its low end: `FINAL`, `REPLIES`, `TOLD`, `ROW`, `KEPT`, `ENDED`,
`ASKED`, `ANSWER` and `WAITS`, one bit each; the ring's head and tail, 3 bits each; its ready bits, 4; and the count of a
group's drops in what is left, 13 bits on a target of 32, over the 4 the build asserts. It saturates, as before. A build
that owes no answers and tells its declarations at once keeps the word as one byte, which these bits fill but for `WAITS`, a bit such
a build has no use for: a further bit it needs is given a place among the low eight. The two words of `EndFlags` are
gone, and `gated` goes with its step. RAM +0.

## 5. Steps

| step | what | deletes | estimate | state |
|---|---|---|---|---|
| ST-RX3a | the marks' rule: its model tests and their controls, no reader moved | | none | made |
| ST-RX3-1 | the program's read hands its seat to the read by a last call, so no frame of the door stands under the turn | `read_seated`; the frame of `read_direct` under a turn | 80 B of stack **M** | made |
| ST-RX3-2 | `ENDED`, `ASKED`, `ANSWER` and `WAITS` in the work word; a walk serves them behind one test | `EndFlags`; the asks of 6 to 8 and 10; the look after a row that was stepped | 40 to 55 instructions | made |
| ST-RX3-3 | a request from outside and a move of the link's session told by the due word; the facts told only where a mark says so; a quiet step reads one word a row | the asks of 12, 13's second, 14 where nothing moved, 22, 24's of the facts | 80 to 110 instructions | made |
| ST-RX3-4 | `GATED` and `PLACING` in the work word. Neither fact is in the build of one thread | the words of 9 and 11 | 5 instructions, with a router or with threads | open |
| ST-RX3-5 | the walk of a build of one face reads its link's own due word and asks the session nothing | `ASKS_OUT_OF_BAND` in that build | the 80 B of section 8.1 | open |
| `CHAINS` | row 17 as a bit | | the build of one thread pays nothing for 17 as it is | open: made only if a count in the build of threads shows it pays |

The instructions, the misses and the stack of ST-RX3-1 to ST-RX3-3 are not measured yet: the figures above are the
design's estimates, and the 80 B is the frame of `read_direct` as painted at `69c8dff1743`. Their images are in
section 8.1.

Together 130 to 180 of the message's 5,037, 530 to 730 B of code **E**. At 38 B a line, the fullness of `row_turn` **M**, that is 14
to 19 lines if the branches left are taken out of the turn's lines (rxs), and about half of it if they stay between them.
Against the distances of section 0 (24 with threads, 12 in one) it is not shown to win a cell by itself.

## 6. Done when

- a marked turn of a row that owes nothing loads the work word twice, the due word once and the facts' word once, and asks nothing else
  of the row, the link's session or the engine's store: held by a test that counts what a turn asks (that the session is
  not read: `a_step_that_finds_a_link_marked_turns_its_row_with_no_look`);
- every word this note says goes is gone, with no second place for its fact;
- the row's lines and the message's instructions, counted by the same runs as section 1, are less in both forms, and RAM
  +0 in the four images;
- the judged cell is won back: the first-level misses of a gathered receive in the build of one thread, 376 on main
  `cbb475cae40` and 508 on `9e1b333940e` **M** against the target's 168. The bodies that run at every turn are what this
  replacement makes smaller, so it is not done over 376;
- the stack of the second session at its peak is not over that of the main it is measured against (section 8.2);
- every row of section 8 is repaid or refused by a measurement.

## 7. What this note does not claim

- That the 62 cells are won by it. The record's reading and the hand-out hold more lines than the turn does.
- Any count on the sha the code will be written on: rxs-O and rxs-U moved some of these lines.
- That `stirred` can go. The dues of the life and the pump are still written beside the row's words.

## 8. Completion proof: what the receive's steps owe

The steps rxs-K, Q, F, M, ST-RX1 and ST-RX2 (`rx-session.md` 2.7 to 2.15) land before this one and grew the images and
some cells. Each growth is a debt here, with what it stands in for and the step that repays it. Measured at
`9e1b333940e` against main `cbb475cae40` **M**.

### 8.1 The images: pdef +1,312, api +1,296, ship +1,108, nostd -16, RAM +0

| body | pdef | what it is | the old body, and when it goes |
|---|---:|---|---|
| `Session::seat_wait` | +848 | the wait kept from one read to the next: the rows looked at first (`look_rows`) and the entries put anew only where one moved (`gather_faces`). It took the place of `Session::rung_alone`, of the second reading of the moved entries and of the flags of ports, scouts and dials kept apart, all deleted by rxs-K | the way that puts every entry at each wait stands beside it in the same body, for links whose stacks move an entry by a timer no row is told of (`wz_link_steps`: QUIC, DTLS). rxs-W deletes it, once those stacks write their due into the row's one due cell |
| `SiteFacts::placed_wait` and `SiteFacts::wait` | +84, +79 | the entry a row's wait puts, read off the row's words | with rxs-W: one way of making a wait asks one reading of the row |
| `Session::pump` | +116 | the marks of the wait before it, kept and let go of | with one-read step 5, which writes the pump and the turn as one body |
| `Session::assemble_unpublished` | +92 | the kept look's words, made with the session | stays: the words are the replacement's own. Counted against it |
| `poll_on`, `Session::wait_rows` | +60, +53 | the entry a wait woke on, answered to its caller | with rxs-W |
| `Session::step_due`, `step_owed`, `rows_due_us` | 0 | the turn's second reading of the words the look read, which the step after rxs-K owes | with one-read step 5 |

ST-RX3-1 to ST-RX3-3 take part of it back. At `9ed9ef4d6d0` against main `fa6266b094f` **M**: pdef -688, api -640,
ship -768, nostd +80, RAM +0. The table is of `9e1b333940e` and is not counted anew by body. By the sums, pdef owes 624,
api 656, ship 340 and nostd 64.

nostd's 80 is owed by ST-RX3-5. Its walk asks the session itself whether a request stands, and it carries the re-arm and the
hold of the due word that make the question needless elsewhere: `read_due` +83, `settle_blocking_expiry` +28 and
`close` +16 **M**.

The replacement is complete where `seat_wait`, `SiteFacts::wait`, `placed_wait`, `poll_on` and `wait_rows` are together at
or below what main had before rxs-K, and pdef, api and ship are no larger than at `cbb475cae40`.

### 8.2 The stack of the build of one thread

The peak of the second session grew 64, 7,320 to 7,384 **M**. The painting starts 560 B under the program's call, so its table
gives the last frame only what lies under that line; the frames whole:

| frame | main | `9e1b333940e` |
|---|---:|---:|
| `zp_spin_once` | 48 | 80 |
| `pump`; since ST-RX1 `read_direct`, which holds `turn_marked` | 176 | 224 |
| `row_turn` | 272 | 256 |
| `walk_read` | 192 | 192 |
| together | 688 | 752 |

The sums less 560 are the 128 and the 192 the painting read **M**; the frames are those of an earlier pair of builds and not
measured anew **E**. Where the door is shut the read stands on `read_direct` and on `pump` at once, 784 under the walk's
frame: the two peaks of the recovery grew by it, 3,960 to 4,104 and 5,936 to 6,224 **M**.

At `69c8dff1743`, the branch as it landed, the peak is 7,416 against 7,272 of its main **M**. The answering side of a
query took 192 off the peak of a later main without the door, 7,128 at `a7f89afbc80` **M**; the two together are not
measured.

| what repays it | whose |
|---|---|
| the door's frame is gone before the read is called: 80 **M** as painted | ST-RX3-1 |
| the marked turn and the pump stand in one frame, not on each other | the one body of the rows, `rx-session.md` |

### 8.3 Cells lost now that were not

| cell, build of one thread, first-level misses | main | `9e1b333940e` | target |
|---|---:|---:|---:|
| declare a publisher, second session | 297 | 315 | 298 |
| declare a subscriber, second session | 747 | 822 | 825 |
| a gathered receive of deletes with options | 428 | 553 | 521 |

The second is under its target and lost all the same: a cell is won by more than the count's margin. No line count was made at that tip, so what grew is not known. Each is won back, or its lines are counted and its owner
named, before the replacement is complete.
