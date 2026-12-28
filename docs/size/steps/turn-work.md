# A turn runs only what has work (replacement ST-RX3)

Status: 2026-12-24, replacement **ST-RX3** (`deploy/size-steps/register/ST-RX3.toml`). Its steps ST-RX3-1 to ST-RX3-3
are on their branch; section 5 says what each took and what is open. Sections 1 and 2 are the design they were written
by, and section 2 says where the code took another way.
Kind: a structural replacement, judged at its completion (section 6).
Figures are **M** for a count of a run, **R** read from the source on `st-rx-door` 9e1b333940e, **E** estimated.
The bodies the questions stand in (`turn_marked` until `one-read-5b`, `row_turn`) and the taking of rare branches out of them are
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

### 1.2 The step's door (`Session::door` since one-read-5f, asked by both steps of a message)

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
| ST-RX3-4 | `GATED` and `PLACING` in the work word. Neither fact is in the build of one thread | the words of 9 and 11 | 5 instructions, with a router or with threads | dropped: five instructions win no cell that is lost, and no body goes with them |
| ST-RX3-5 | the walk of a build of one face reads its link's own due word and asks the session nothing | `ASKS_OUT_OF_BAND` in that build | none: the question is three loads, about 24 B, and reading the word is no less (section 8.1) | refused |
| ST-RX3-6 | the session's answer about a unit goes back to the link by the call's return, and whether the link keeps its input goes with the unit (section 9.2, A) | `SessionDatagramLink::keep`, `read_on` and `keeps_input` for a link of one peer; the asks of `Asked` between them | 2 to 3 lines **E** | made |
| ST-RX3-7 | the walk asks its link what it holds once a take, and its end tells the answer (section 9.2, B) | `FaceRx::takes_on`, `ReadFacts::after_step` and the ask of the link where its facts are told | one ask of the link a turn | made |
| ST-RX3-8 | the marked turn folds one instant a row, until when it rests, with 0 where it owes (section 9.2, C) | `SiteFacts::turned_to_rest`; the flag of what is left and the row's facts read apart from its dues in `turn_marked` | 4 lines **E** | made |
| ST-RX3-9 | the arms no common turn takes are said cold, so they lie behind the bodies (section 9.3) | the arms between the turn's lines | not estimated: the count of the full lines is in 9.3 | made |
| ST-RX3-10 | the marked turn is a pass of the pump over the rows the marks name, in the one walk of the rows (section 8.2) | `turn_marked` as a body of its own; the second loop over the rows | not estimated; the frames of 8.2 are its measure | made by `one-read-5b`: the pump's loop is told which rows the marks name |
| ST-RX3-11 | a declared token's key is composed in the room that hands it out (section 8.2) | the room of a key in the frame of `read_token_view` | 256 B of stack **E** | not made here: main has it, made by the step that reads a peer's declaration (`6eccb9562eb`) |
| ST-RX3-12 | a tick that ended silent owes its KeepAlive, and the one send of a turn pays it (section 8.1) | the second send of a KeepAlive in `read_due`, and the second ask of a held link in one turn | the 80 of nostd | made |
| ST-RX3-13 | a message on a key with a plan is walked by the rows the plan names (section 9.6) | the question put to every row of the table whether the plan names it | 1,396 instructions a message on two keys in turn with sixteen subscriptions **M** | made |
| ST-RX3-14 | a key's facts are read where a row's answer asks for them (section 9.6) | the facts read as each message's fan and each query's pin is made, the depth of the key asked before the match, and the match of two keys handed both keys' facts | 143 instructions a message on a planned key and 179 on a new one a wildcard meets **M** at main | made |
| ST-RX3-15 | a link knows a Push by the bytes of one it kept, whatever key it is on (section 9.7) | the four Pushes kept with threads and their search, the noting of a Push by its hand, the naming a read team kept beside it, and that team's own hand of a Push | 1,470 to 1,570 instructions a message on another key in one thread **E** | made |
| ST-RX3-15b | the keys a peer's ids name are kept as they are told, sixteen a link with threads; in one thread a key and its row are told in one lookup of the peer's row (section 9.8) | the hold of the session for each message on another id than the last; the walk, its room and the second copy of the key for a key one row hears | a message on another id: 811 to 300 instructions with threads, 847 to 350 in one **E** | made |
| `CHAINS` | row 17 as a bit | | the build of one thread pays nothing for 17 as it is | dropped: no lost cell is shown to move by it |

The figures above are the design's estimates, and the 80 B is the frame of `read_direct` as painted at `69c8dff1743`.
What the measuring lane read of ST-RX3-1 to ST-RX3-3 together, at `aafb05f6a10` **M**: every receive takes about 105
instructions less with threads (1,024 B 3,743 to 3,638, with a time 4,056 to 3,951); in the build of one thread a gathered
receive misses 182.5 lines, 198.3 before, against the target's 188.1, which its judge calls undecided. The stack is in
section 8.2 and the images in section 8.1.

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
- That `stirred` can go. It went with one-read-5f: the look's own word says it.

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
| `Session::step_owed`, `rows_due_us` | 0 | the turn's second reading of the words the look read, which the step after rxs-K owes | with one-read step 5 |

ST-RX3-1 to ST-RX3-3 take part of it back. At `9ed9ef4d6d0` against main `fa6266b094f` **M**: pdef -688, api -640,
ship -768, nostd +80, RAM +0. The table is of `9e1b333940e` and is not counted anew by body. By the sums, pdef owes 624,
api 656, ship 340 and nostd 64.

At `9bcc1bda5d0`, those steps joined with the held-place read and with the repeats read by their bytes, nostd is +80
against main `4023e06d37b`, RAM +0 **M**. The other three images are not measured there. The held-place read is a defect fix
that landed before it: nostd +16, pdef +144, api +144, ship +64, RAM +0 against main `1c4cd2d0555` **M**. It is not of
this replacement, and it is owed where `seat_wait` shrinks (`rx-session.md` 2.20).

nostd's 80 is repaid by ST-RX3-12, below. It was first laid to ST-RX3-5: the walk of that build asks the session itself whether
a request stands, and it carries the re-arm and the hold of the due word that make the question needless elsewhere,
`read_due` +83, `settle_blocking_expiry` +28 and `close` +16 **M**. Read again at `2fc1eb59808`, the question is three loads
and a jump in `row_turn`, about 24 B **M**, and a read of the word in its place is as long **R**. The re-arm and the hold stay
whatever the walk asks: the link's timers skip the reading of their deadlines by the word held (`read_due`) **R**.
ST-RX3-7 does not repay it either: at `bf727e9b312` against main `7c6412f307f` **M** `row_turn` is 28 less and `walk_read` 17
more, and the image is what it was. The body it asks, `LinkBody::holds_input`, 54 B, stays: the compiler lays the walk's one
ask at the run's first turn and at its foot.

What pays it is where the growth was, the timers' turn. `read_due` held two sends of a KeepAlive, each compiled into it: the
tick's, and that of one owed since the link had no room. Now a silent tick owes its KeepAlive and the turn's one send pays what is
owed. The debt is taken before the send, so of two threads that judge one tick one sends, and it is put back where the link has
no room. A held link is asked for once a turn, where the tick's refusal was followed by the owed one's. With ST-RX3-13 in the same tip, at `fc954babfa7`
against main `319120f0588` **M**: nostd -144, 106 of it in `read_due` and 41 in the pin, which reads a row's fence after its
reach; api -128 and pdef -128, 132 of each in `read_due`; RAM +0 in the three. Without the step of the pin nostd was -112,
32 past the debt.

**The arms said cold owe 316.** At `fdb4c193ee4` against main `57d5640d7da` **M**: pdef +316, api +316, nostd +0, RAM +0. Three
bodies left the ones that called them, and the callers did not shrink by as much (api image, bytes):

| body that left | its size | its caller | the caller before and after | less the body | what the caller grew by itself |
|---|---:|---|---:|---:|---|
| `RxRegion::leave` | 174 | `StreamFlow::receive` | 4,696 to 4,664 | -32 | 142: the unit's answer, one more way to its claim, padding 65 to 94 |
| `ReadFacts::of_word` | 91 | `row_step` | 1,195 to 1,227 | +32, with the next row | 186 for both: 31 jumps to 37 and longer, 204 B to 233, a second way out, and answers passed through the stack |
| `ReadFacts::word` | 63 | `row_step` | | | |

Each body has one caller, so none is shared: the growth is the price of the arms of ST-RX3-9. ST-RX3-7 takes 107 of it back
from `row_step` and 48 from each of the two images **M**; 268 stayed owed in pdef and in api, 140 of it after ST-RX3-12. It is repaid where the marks that
do not pay are taken off `row_step`, or not at all.

**The library of the forms that both products have.** The build of threads grew 31,397 B from `4b5e47a8740` to
`57d5640d7da` **M**. Of its large bodies two are of this note's path:

| body | before | now | what it stands in for | the old body |
|---|---:|---:|---|---|
| `row_step` | 0 | 4,035 | `row_turn`, 3,226, whose walk it holds: +809 for the debts served and left behind one test, and the facts told only where a mark says so | gone |
| `turn_marked` | 0 | 1,637 | a turn over the rows the marks name | gone since `one-read-5b`: `pump`'s own loop, 2,086, passes the rows no mark names |
| `StreamFlow::receive` | 2,984 | 4,462 | the copying way, with the way that reads where the socket holds its bytes beside it in one body: +1,478 | the copying way stays, a kernel's socket has no other; `rxs-R1` gives the other a body of its own |
| `try_read_by` of a link in the program | 0 | 1,138 | `try_read`, 979 | gone |

What is left at the replacement's end is not measured: it is read again on the main that holds `one-read-5b` and `rxs-R1`.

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

With ST-RX3-1 to ST-RX3-3, at `aafb05f6a10`, the frames of a put received in the second session go from 3,720 to 3,640 B
and with an attachment from 3,752 to 3,672 **M**: the 80 of the first row below. The deepest path, a query answered, read
32 more than its main; the measuring lane lays that to the older base's `TxRoute::push`, 400 B against 288, and it is not
measured on the joined tip.

| what repays it | whose |
|---|---|
| the door's frame is gone before the read is called: 80 **M** as painted | ST-RX3-1 |
| the marked turn and the pump stand in one frame, not on each other | `one-read-5b`, the one body of the rows, `rx-session.md`, which does what ST-RX3-10 was to |
| `receive`'s frame grew 32 B with the unit's answer returned (ST-RX3-6): 552 to 584 in nostd, 504 to 536 in pdef **R** | made: the link says where its buffer stands while it lends, and the receive reads it back. The frame is main's in both images, 552 and 504 **R** |

The second is repaid by none of ST-RX3-6 to ST-RX3-9: they leave the two bodies as they are. The frames under them are in
section 9.5. The frames in the third are read
off the images at `cef7f9f5385` and `1b8fb0a3319` against `e898d61c586`, and no stack is painted there. ST-RX3-10 was written once on an older
tip, whose bodies have changed since: `one-read-5b` is written over these, and names the four changes it takes the place of.

**The peaks of the first session, build of one thread.** Main `57d5640d7da` reads 4,072 where a token is declared to a session
that watches, 4,024 where it is told of it again and 3,576 where the arrivals come, against 2,840 **M**. The first, frame by
frame:

| frame | bytes | what takes it off, and whose |
|---|---:|---|
| the slot, the row and the key taken for the token (`word_at`, `take`, `take_span_slot`, `bind_place`) | 312 | stays |
| `RemoteDeclPeer::bind` | 96 | stays |
| `KindDecls::read_token_view` | 368 | 256 of it are gone since `6eccb9562eb`: the key is composed in the room `declare_token` keeps for it already **R**, not painted anew |
| `lend_token` | 496 | stays |
| `DirectSink::declare` | 208 | stays |
| `declare_token` | 336 | stays: the room of the token's key, handed with the session let go of |
| `lend_view` | 480 | `S2Q-15b` walks the record once the take returned |
| `walk_behind_front` | 592 | `S2Q-15a` in part, `S2Q-15b` whole |
| `OnUnit::new::call`, `receive`, `take_held` | 928 | `S2Q-15b` |
| `walk_read`, `row_turn` | 256 | stays |

`S2Q-15b`'s own count of what is left after it is 2,878 **E**, 38 over; with the token's key composed in its caller's room, as main does now, it is 2,622 **E**. The other two peaks have
no table yet: they stand on the same five frames of the receive, and what is above those is not read.

### 8.3 Cells lost now that were not

| cell, build of one thread, first-level misses | main | `9e1b333940e` | target |
|---|---:|---:|---:|
| declare a publisher, second session | 297 | 315 | 298 |
| declare a subscriber, second session | 747 | 822 | 825 |
| a gathered receive of deletes with options | 428 | 553 | 521 |

The second is under its target and lost all the same: a cell is won by more than the count's margin. No line count was made at that tip, so what grew is not known. Each is won back, or its lines are counted and its owner
named, before the replacement is complete.

## 9. A receive: what its five largest bodies still ask

The build of one thread, a step that finds the link marked, first-level misses of the receiving session, the mean of twenty
link orders **M** (`be27247ec14`, which does not hold ST-RX3-1 to ST-RX3-3). The two columns run the same instructions and
miss differently, so a miss count is not the lines a body passes: in the first column part of the lines stayed in the cache
from the batch before. The second is nearer to the lines passed. Bytes passed are the instructions at 4.08 B **E**, and
they are too many where a loop runs twice.

| body | 64 Puts in one batch | one Put with an encoding | instr | B a line, second column **E** |
|---|---:|---:|---:|---:|
| `row_turn`, with `row_step`, `walk` and `tell_facts` in it | 21.8 | 27.7 | 232 | 34 |
| `StreamFlow::receive` | 20.4 | 25.2 | 257 | 42 |
| the call of a unit (`take_input`'s closure), with the walk of a Frame in it | 16.8 | 20.4 | 201 | 40 |
| `take_repeats`, with `hand_repeats` and `hand_stretch` in it | 16.7 | 19.8 | 199, 196 | 40 |
| `turn_marked` | 15.3 | 19.7 | 240 | 50 |
| together | 91.0 | 112.8 | 1,129 | 41 |

The table is counted anew on the first sha that holds ST-RX3-1 to ST-RX3-3, before a step below is written: they shrink
`row_turn` and `turn_marked` already.

### 9.1 What is read twice, or split between two bodies

All of it is read off the source **R** at `9bcc1bda5d0`.

| fact | where it is made | where it is asked again in the same turn |
|---|---|---|
| what the session wants after a unit: nothing, keep it, read on | the unit's call | it writes it into the link's `Asked` through the link's tag (`keep`, `read_on`); `receive` loads `Asked` after the call, at the head of its loop, as it reads the front and as it ends |
| whether the link keeps its input where it lies | the link's kind, known as it lends | the unit's call asks the link through its tag (`keeps_input`) |
| whether the link holds input behind the batch | the end of `receive`, which writes `Behind` | `input_held` after the take (`takes_on`), and again as the facts are told (`ReadFacts::of_link`): 3.4 to 4.0 misses, 66 instructions for two calls **M** |
| whether the link waits for a buffer | `receive`, which has the buffer or finds none | `waits_for_buffer` as the facts are told: 2.6 to 2.9 misses, 21 instructions **M** |
| whether the link carries datagrams | the link's kind | `receive`, `read_room` and each `input_held` |
| whether the row waits on input alone | `tell_facts`, which compares the facts with those of a standing link | `turned_to_rest` in `turn_marked`, with the owed write and the sorted input |
| when the row is due | the end of `walk`, which writes the pump's due | `row_step` loads the life's due, and `row_waits_until` in `turn_marked` the pump's, the life's and the link's word |
| whether the link is established | the row's facts | `take_input`, the walk's end, and `turned_to_rest`; each unit reads the machine's state besides, which it must, as the unit before may have moved it |
| the marks of the links | the door | `turn_marked` as it sits and as it ends |
| whether a link joined | `one_link` as a run begins | the first stretch of the run, by the same count. Only a build whose faces join links has it |

### 9.2 The joined forms

**A. The unit's answer is the call's return (ST-RX3-6, made).** `OnUnit::call` hands the unit with whether its link keeps
input, and returns an `AfterUnit`: passed, read on, or keep. The link writes `Asked` once from it. The one caller in the
engine that answers a link of one peer is `take_input` **R**, so `keep`, `read_on` and `keeps_input` left that trait with
every body that forwarded them. `leave_lent` stays: it is asked only where a dispatch stopped, which no plain turn does,
and it has to be asked then, as a pool may be told of from inside the call. A group's receive has its own `keep` and is
not touched. `Asked` stays a cell of the link and does not
become a flag of the loop: the compiler copies the whole loop for a flag that its first turn sets, as the body's comment
says. Three asks through the tag and three loads go, about 26 instructions, 2 to 3 lines **E**.

**B. The walk asks once a take, and tells the answer (ST-RX3-7, made).** The run asked its link what it holds to go on
(`takes_on`), and the step asked it the same again to tell the row's facts. Now the walk asks once after each take, and its
end is the last answer: `Walked::Held` where the link holds more, `Walked::Done` where it holds none, and the facts are told
from it. A walk that took nothing leaves none to read at once, whatever the link says: that rule was `ReadFacts::after_step`
and is the walk's. One that served the face's time alone asks as well, having read nothing.
The ask stands behind the hand of what a take left (`hand_left`), whose callback may move what the link holds: a step that
walks a record there after the take (`S2Q-15b`) finds it in its place. The design had `receive` answer at its own end, which
is before that hand, and so needed a search of the model checker; asked where the run asked already, the answer ages by no
more than the ask did, and none was made. `waits_for_buffer` is asked where it was: it says what no take answers, that a
buffer of the pool came back.
At `bf727e9b312` against main `7c6412f307f` **M**: nostd +0, pdef -48, api -48, RAM +0. `row_step` is 107 less and a group's step 64
more, whose walk now tells an end that nothing reads. No line of code of a turn is counted yet.

**C. One instant says until when a row rests (ST-RX3-8, made).** `rests_until` reads one word for the row's facts and its
three dues, and answers the earliest, or 0 where the row owes: an instant that came, which `step_found` answers `Owed` and
leaves nothing by, so the flag beside the due is gone. `turn_marked` folds it with the session's. The design had the step
hand that instant up. Built so, `row_step` answered two words through memory and grew 224 B in pdef, whose
program makes no step and never reads them **M**; with the life's due alone handed up it grew 115 **M**. So the marked
turn asks it, and `row_step` is what it was: 0 B in pdef **M**. The reader's stand-up lies in the marked
turn, as every such turn ends by it. What another thread writes after the walk is not lost by it: a send that owes
a write, a due that is moved and a link asked to end are read off each row at the next step's door (section 3), before a
quiet step is answered. About 40 instructions, 4 lines **E**.

**D. Refused.** Handing `established` down saves under one line, and the unit's call would trust a fact that the unit before
it may have ended. The marks are read at the door, in the seat and at the end because another reader may sit between; in the
build of one thread none can, and it is ten instructions.

**E. The rows' stretch.** `hand_stretch` asks that the session is open, that no link joined and that the rows are unmoved at
every stretch, and `runs_cut` moves with each of them. A stretch that follows one with that count unmoved needs none of the
three. It saves nothing in this scene, whose batch is one stretch. The body is the push runs' (`rx-session.md` 2.17).

### 9.3 What the joins do not reach

Together A to C are 11 to 13 lines **E**: 6 to 7 in the five bodies and 5 to 6 in the two that leave the turn. The larger
loss is that the lines are not full. `turn_marked` passes 50 B a line; the other four pass 34 to 42, because arms that no
such turn takes lie between those it takes. Were the four as full as `turn_marked`, they would pass about 18 lines less
**E**. The arms in `receive` are a handshake read through the buffer, a unit too long, the framing's end and its refusal, and
the move of a part of a batch; in `row_turn` they are the debts, the group's row and the facts of a link that moved.

The measuring lane listed, for one receive at `11be026917c`, the instructions of each line it passes and how often each ran.
One Put of 8 B passes 277 lines with threads and 234 in one, and 57 and 60 % of their bytes run **M**. Of what does not run, 73 to
77 % are arms inside the bodies; the rest is the bodies' ends. With every such arm gone the lines would be 202 and 180, a
floor that counts no byte of the jumps to where the arms went. By body, the lines now and that floor:

| body | with threads | one thread | what lies between its lines |
|---|---:|---:|---|
| `StreamFlow::receive` | 25, 16.2 | 23, 17.0 | the buffer kept, no buffer, an empty batch, the part moved, the failed read |
| `row_step` (`row_turn`) | 20, 11.2 | 18, 10.5 | a group's row, a row no mark names, the debts, the due read anew, the facts of a link that moved |
| the call of a unit | 24, 16.0 | 22, 14.8 | a control unit, a unit out of its order, the Requests of a walk that stopped |
| `turn_marked` | 24, 18.0 | 22, 16.5 | no mark to turn, a row looked at, the word read anew, the pass's end |
| `zext_transport_received` | 8, 4.0 | 7, 4.0 | what the call leaves due, its refusals |
| `walk_read` | 11, 8.2 | 10.4, 7.8 | a group's hand, a router's |
| `AppStreamSocket::try_read` | 10, 7.2 | 10, 7.2 | the room given back, the link's end |
| together | 122, 80.8 | 112.4, 77.8 | |

The first five are marked; `walk_read` and `try_read` wait for the step that moves them. Of a unit's call, the arm of a head read out
of line and that of a walk stopped at a Request are left: a priority said and a query take them. The lines after are the
measuring lane's to count.

The call of a unit is also held to its instructions: at most 212 for one received put with threads, what it ran at
`98c14191105`. The measuring lane counts 4 more at `6c4383280a5` **M**, and a step that leaves it above 212 is not complete.

**Against the cells it is for**, by the misses of one receive, the mean of twenty link orders at `11be026917c` **M**. At most
41.2 lines leave with threads and 34.6 in one thread by the floors above, and A to C take 11 to 13 besides **E**. A line taken is
a miss saved only where the receive is cold in all of it, as it is in each of these.

| receive | with threads: ours, target, to save | one thread: ours, target, to save | reached by the marks alone |
|---|---:|---:|---|
| gathered | 221.9, 226.7, 0 | 188.3, 188.6, 0 | |
| gathered, encoding | 283.0, 253.3, 29.7 | 260.4, 221.6, 38.8 | with threads; in one thread only with A to C or the repeats' own arms |
| gathered, priority | 263.4, 249.3, 14.1 | 238.1, 215.4, 22.7 | both |
| gathered, segments and a time | 302.7, 282.0, 20.7 | 277.6, 240.0, 37.6 | with threads; in one thread not |
| gathered, a time | 285.3, 267.4, 17.9 | 258.2, 231.0, 27.2 | both, in one thread with 7 lines to spare |
| encoding | 275.5, 257.5, 18.0 | 252.8, 223.6, 29.2 | both, in one thread with 5 lines to spare |
| a time | 271.3, 266.2, 5.1 | 249.2, 233.7, 15.5 | both |

The floors are what no build reaches, so a cell with few lines to spare is not promised. Segments with a time in one thread is the
furthest: it needs the marks, A to C and the straight read of the time's nine bytes, whose loop out of line misses 8.9, all three.

**The arms are said cold where they stand (ST-RX3-9, made).** `core::hint::cold_path()` as an arm's first statement has the
compiler lay the arm behind the body it is in. No body and no call is added, which is what taking an arm out of line costs
where the arm is small. The arms of a datagram and of a placed read are left as they are, being another link's common way.
A body that only answers which arm is taken (`front`) says none of its answers cold: with the hint in it the build for size
made the answer first and went to the arm by a table, twice in the loop, 237 B more in `receive` **M**.

A layout chosen for one order of the objects is no gain: a line counts only where it is outside the range of the twenty
orders.

### 9.4 What a sample with an option misses more than a plain one

With threads, `9bcc1bda5d0` **M**. Fourteen receives still lose, all on misses.

| receive | instr | misses | target's misses |
|---|---:|---:|---:|
| 8 B | 3,371 | 199.6 | 247.5 |
| the same with a report asked for | 3,372 | 255.6 | 249.9 |
| 64 B | 3,393 | 200.9 | 251.8 |
| the same in two slices | 3,393 | 258.4 | 255.8 |
| a priority said by the publisher | 3,436 | 202.5 | 253.7 |
| the same priority said by the put | 3,434 | 255.9 | 255.5 |
| a time, 8 B | 3,628 | 273.3 | 265.9 |
| an encoding | 3,628 | 276.6 | 256.7 |

**Most of it is not the option's.** The three pairs run the same number of instructions, within two, and miss 53 to 58 more.
What differs is the put before the receive. Read so, and not traced: a sender that passes more code pushes the
receiver's lines out. The build of one thread shows the same, 162.0 and 225.7 at 2,892 and 2,893 instructions
(`aafb05f6a10`). The target moves by 2 to 4 in the same pairs. So about 55 of the 75 misses that an option adds come back
only where a put that says something beside its payload passes less code, which is the send's to make. A line taken from
the common turn counts whole in every one of the fourteen, since the turn is cold in each.

**What is the option's** is what is over 256: about 21 for an encoding and 17 for a time.

| part | encoding | time | misses in the build of one thread |
|---|---|---|---:|
| `read_body`'s arm for the two, a cursor and a frame of its own | yes | yes | 8.3, 8.5 for the body whole |
| the codec's reader of the encoding, out of line | yes | | 3.5 |
| the reader of a number of any length, out of line, for the time's nine bytes and its clock's id | | yes | 8.7, 3.2 to 3.9 without a time |
| the C sample's view of the part, written as the program first asks | yes | yes | under 3.5, not named by the table |
| `z_encoding_equals`, which the program calls | yes | | 3.7 |
| in a batch, the end of a stretch and the start of the next at each message, as what the tail says is no payload alone | yes | yes | not counted |

What answers each:

- **An encoding.** Step V1 of `rx-session.md` 2.23, not built: with no time before it the encoding is part of the front, so
  a repeat reads none, and a batch is one stretch. The first two rows and the last go, 9 to 12 lines **E**. The view is
  then written once a stretch.
- **A time.** V1 takes the last row alone. The time's digits change at each message and are read. A number of nine bytes
  is read by a loop out of line, and the reader is the generator's: a straight read of the known width is asked of it, not
  written here.
- **Both.** A to C above, 11 to 13 lines.

By these sums one Put with an encoding, 19.9 behind, and one with a time, 7.4 behind, would be under the target **E**, by a few
lines for the encoding. The batches are 33.4 and 20.0 behind. With V1 a batch with an encoding comes down to what a cold plain
batch misses, 268 to 279, and A to C leave it at 255 to 268 against 252.2: not shown to win without the send's part or
the fuller lines of 9.3.

### 9.5 What stands under a received message, frame by frame

The build for speed in bytes a frame, as the measuring lane read them **M**: one thread at `6ea73786120`, threads at
`e898d61c586`. The image is pdef with ST-RX3-8, whose walk of a unit is inside `receive`. "Lives" is what the image reads
again after the call down the chain, by a backward walk of its code **M**. A value lent down by its address lives as well and
is named apart: its bytes are the room between it and the next slot **E**.

| frame | one thread | threads | image | lives past the call: read again; lent down | what it is | whose |
|---|---:|---:|---:|---|---|---|
| `hand_push_apart`, which lay in `lend_view` of a Push with threads alone | - | 552 | - | not called by a plain put | the hand to a thread that waits: the sample lent, its source, the pinned subscribers | st-rx, made a body of its own |
| `row_turn`, `row_step` with threads | 272 | 288 | 152 | 21; none | the row's step | st-rx |
| `walk_read` | 448 | 480 | 488 | 44; nearly all of it | the room of a message kept (`AskPlace`, 224), the sink of the read (128) | s2 |
| `take_held` | 192 | 192 | 184 | 9; up to 130 | the input's turn, the session's handle | st-rx |
| `receive` | 336 | 320 | 504 | 320 to 336; up to 60 | the batch's bytes and its unit | st-rx |
| the call of a unit | 368 | 384 | in `receive` | in `receive` | the unit, the frame's facts, the walk's rules | st-rx |
| `walk_behind_front` | 576 | 592 | 168 | 60; up to 50 | the cursor and the records' hand | st-rx |
| `lend_view` of a Declare | 480 | 480 | 472 | 133 to 153; the view | the declaration's view | st-rx |
| `lend_view` of a Push | 592 | 1,200, about 630 with the first row out **E** | 632 | 40; the view | the Push's view, about 540 | st-rx |
| `lend_view` of a reply | 784 | 784 | 776 | 41; the view | the reply's view | st-rx |
| `lend_view` of a Request | 912 | 912 | 808 | 106 to 201; the view | the Request's view | st-rx |
| `hand_lent_push_held` | 1,008 | 1,104 | 792 | not read | the key's row (264), the sample (176) | s2 |

A Declare in the build of one thread stands on 2,496 before its own work begins: the 96 of `row_turn` that the painting
counts, and 448, 192, 336, 368, 576 and 480 **M**. The scene that watches allows about 1,000.

**What the steps of this note take from these frames.** ST-RX3-9 lays an arm elsewhere in the same body, so its slots stay: 0.
ST-RX3-6 gave back the 32 it had cost `receive`. ST-RX3-8 changes `turn_marked`, which is not among them: 0. The body of the
hand to a waiting thread takes the first row off every put with threads that hands to none: about 552 **E**, to be painted.

**Cutting the five middle frames does not reach that bound.** In the image's own form, whose walk of the records fits in 168
where the build for speed takes 576, the Declare still stands on about 1,970.

**So a message that is not a repeat leaves them.** A Request already does: the walk keeps the message in the room of its row
and stops, the frames of the take return, and the reader hands it (`hand_left`). The same way for a first Push and a Declare
is the step of the one who holds `walk_read`. A Declare then stands on 96, a `walk_read` of about 240 once its message's room
is the row's, and its own 480: about 816 **E**, 1,680 less. The five stay under a repeated Push alone, whose path is 2,600
against 2,344 by that owner's count, and this note's steps on them are held to that path.

### 9.6 A message that is no repeat of the one before it

The read of a repeat remembers the key of one message in the build of one thread and of four with threads. A program that sends on
more keys in turn pays the whole way for each message. Instructions of the receiving session for one put of 8 B, sixteen exact
subscriptions, at main `d1ca3bd473b` and with threads from `d7609b62e75` **M**; the second number is the target's:

| keys in turn | one thread, a read each | one thread, gathered | threads, a read each | threads, gathered |
|---:|---:|---:|---:|---:|
| 1 | 2,832, 4,306 | 395, 1,186 | 3,270, 3,727 | 420, 1,311 |
| 2 | 6,104, 4,315 | 3,387, 1,190 | 3,409, 3,727 | 964, 1,311 |
| 4 | 6,116, 4,320 | 3,398, 1,198 | 3,342, 3,739 | 948, 1,319 |
| 5 | not measured | not measured | 7,030, 3,743 | 3,696, 1,323 |

So remembering more keys is no answer: whatever the count, the key after it pays twice. The whole way itself has to cost less
than the target's.

**The rows the plan names, and no other (ST-RX3-13, made).** The key's plan already named the rows its message reaches, and the
pin walked the whole table all the same, to ask of each row whether the plan names it: 84 instructions a row **M**, 1,260 of the
6,104 with fifteen rows the key does not reach. The walk now goes to the next place the plan names. No plan, no change: a key
named by its text is matched against every row. The tables' own delivery takes the same step. At `39031ca2ecd` against main
`24aba89a32a` **M**:

| case | before | after | target |
|---|---:|---:|---:|
| one thread, a read each, two keys | 6,052 | 4,656 | 4,315 |
| the same, fourteen keys | 6,118 **E** | 4,722 | 4,360 |
| one thread, gathered, two keys | 3,380 | 2,028 | 1,190 |
| threads, a read each, five keys | 7,028 | 5,592 | 3,751 |
| a new key, one wildcard subscription, threads or not | 5,827 | 5,846 | 5,830 |

The last row was a loss made by this step: a walk with no plan asked at every row whether it had one. Since `34b35f5acf1` the step
is taken where the plan is read and in the arm of a planned reach, so that walk asks nothing for it: 5,814 in one thread **M**,
where the row's own numbers are 5,827 and 5,846.

**The key's facts, where a row asks for them (ST-RX3-14, made).** The fan of every message read the facts of its key as it was
made: 143 instructions on a planned key and 179 on a new one **M**, whether a row's answer needed them or not. A pattern that is
the key's text, one that holds a wildcard, and a row a plan names answer without them. The fan now keeps the key as the table of
the plain receive does (`AskedKey`), and a message, a query and the verdict of an own subscriber match by that one rule: the one
that was handed both keys' facts is deleted. A key past the matcher's depth is no case of the fan's any more: the match answers
for it. Each kind of walk in `PinReach::reaches` says who hears it and names its key, and the one match is asked after them, a
token's by the rule of the rest. The images are 32, 80 and 128 smaller (nostd, pdef, api) **M**, RAM the same.

**What a new key pays**, a key no plan holds, both builds **M**: the match of the two keys 451 (`keyexpr_walk`), 218
(`chunk_relate`) and 214 (`relate`), the key's facts 179, and the check of its text 98. That case loses by 48 in one thread and by
704 with threads.

### 9.7 One Push known by its bytes, its key told apart (ST-RX3-15, made)

Section 9.6's table says what a second key costs. The read knew a Push by its bytes only with its key among them, so a key it had
not kept paid for a whole record: its read, its naming, the table's walk and the call begun and let go of. The read now keeps the
bytes of one Push and the key beside them. A record that says all else the same names its key by its bytes; that key is read, its rows
are found, and nothing else of the record is asked.

| part of a message on another key | before | now |
|---|---|---|
| what the record is | the reader, the record's kind, its chains | the bytes kept, compared around the key |
| what its key names | the peer's id, in the lend of the record | the same id, in a hold of its own; none for a key said whole, in a read team's build |
| who hears it | the pin of the lend | the same pin, in the same hold as the key |
| the call | one begun and let go of a message | the same, and one a run for the messages behind it on that key |

The Push is learnt from its own bytes, whoever hears it: it was noted by the hand that found it had reached one row, and kept once the read
told where it ended, so a key two subscriptions hear, or none, was never known. Now such a record is handed by the walk every sample is
(`Session::call_pinned`), and so is each one a judge or the node's clock has a say in. A record of the link that is no Push may name
the peer's keys anew: it forgets the key and leaves the bytes.

A read team's build had a second way to the same end: a copy of the peer's naming a link, and a hand of a Push over it with nothing of the
session held. It is deleted, and `read-team` names `push-runs`. What the one way costs beside it is said here:

- a message on another id takes the session's lock once, where the copy of the last id's key was read with none; a key said whole takes none.
  Two keys in turn, which the read had remembered with threads, took it for every message: section 9.8;
- a session with an interceptor, a peer with a routing namespace that does not keep all, and a face of several links hand each Push under
  the lock. So did a build that counts each record or shares its frames (`transport-stats`, `rx-shared-bytes`), whose repeats were not
  walked: a Push on one key took the lock for each message there, where the copy had taken none. Section 9.8 walks them;
- a build without the receive key plans matches a key told by its id against every row, as one said whole is, where four keys in turn
  were remembered with threads: fifteen rows the key does not reach are 1,260 instructions a change of key at section 9.6's 84 a row
  **M**. The library's package carries the plans, and no lost cell is read without them.

The images at `2ba03481d6c` over main `26a1334d816` **M**: nostd +32, api -96, pdef -128, RAM the same. None of the three names
`push-runs`. The 32 are owed at the replacement's end: the held hand of a Push is six instructions shorter there and 34 B longer.

Instructions of a message, sixteen exact subscriptions, keys in turn past those the read remembered before; the second column is
read at the step's tip by the measuring lane, and is not read yet:

| form | before **M** | now **E** | target **M** |
|---|---:|---:|---:|
| one thread, a read each | 4,656 | 3,084 to 3,184 | 4,315 |
| one thread, gathered | 2,028 | 1,036 to 1,166 | 1,190 |
| threads, a read each | 5,600 | 3,554 to 3,684 | 3,755 |
| threads, gathered | 2,467 | 1,060 to 1,190 | 1,335 |
| threads, a new key said whole | 6,029 | 4,730 | 5,494 |

### 9.8 The keys a peer's ids name, kept as they are told (ST-RX3-15b, made)

Section 9.7's step was read at its tip with threads, and three cells won before it were lost: two keys in turn took the hold of the
session for every message, and with it the whole naming. Of a message on another id, twenty link orders **M**:

| part | before 9.7 | at 9.7 |
|---|---:|---:|
| finding what is known of the key | 99 | - |
| beginning the call | 54 | - |
| `name_repeat`, the hold, the naming, the plan and the pin | - | 524 |
| what it calls: the id's row, the two copies of the key, the rows' walk, the lock's drop | - | 287 |
| lines of the first cache over sixteen messages | 11.6 | 84.3, and 25.0 by which every other body is put out |

The estimate of 9.7 counted 24 to 34 lines for the naming; the body is 46.4 and what it calls 37.9.

The read of a link now keeps the names told last (`KeptNames`): an id, the place of its one row in the lists a read team reads, and the
key's text. A message on an id kept is named by one look, renames the Push kept and begins its call in one read of the lists, with nothing
of the session held; none of the bodies of the table's second half is called. They stand on what the row kept stands on and are forgotten with it.

| one message on an id told before | instructions **E** |
|---|---:|
| the key read off the record, the rest compared | 70 |
| the name found | 15 |
| the Push renamed: two copies | 90 |
| the lists read, the row, its call begun, the lists let go of | 75 |
| the body's own | 30 |
| together, in place of 811 | 280 to 320 |

| cell, with threads | at 9.7 **M** | now **E** | target **M** |
|---|---:|---:|---:|
| gathered, two keys | 27,226 | 19,000 to 19,700 | 20,977 |
| gathered, eight | 27,754 | 19,600 to 20,300 | 21,361 |
| gathered, fourteen | 28,282 | 20,100 to 20,800 | 21,683 |
| a read each, two keys | 4,096 | 3,570 to 3,620 | 3,735 |
| lines, gathered | 301 to 321 | 210 to 225 | 227 to 277 |

The names are of a build whose threads read the links side by side alone. In a build of one thread no one waits for the hold, so nothing is
kept and no byte is added: the key is told of the peer's own row of its id for each message, and the call begun there. That row
holds the key's text and the rows it reaches (the plan, `rx-key-plans`), so one lookup tells both, and where they are one row the
walk with its room for calls is not made (`SessionTables::begin_alone`). The text is copied once, not twice, and the hold is let go
of as one that changed nothing (`let_go_read`), which asks no due and no verdict.

| one message on another id than the last, in one thread | at 9.7 **M** | now **E** |
|---|---:|---:|
| `name_repeat`, the walk's room and the calls' in it | 465 | 90 |
| the id's row found (`find_lent_id`, `find_id`, `lent_raw_space`, `lend_ref`) | 89 | 76 |
| the row by its place, and whether it hears | 148 | 68 |
| the Push renamed | 80 | 60 |
| the hold taken and let go of | 65 | 30 |
| together | 847 | 320 to 370 |
| lines of the first cache | 75 | 30 to 35 |

| cell, one thread | at 9.7 **M** | now **E** | target **M** |
|---|---:|---:|---:|
| gathered, two keys | 24,846 | 16,900 to 17,700 | 19,040 |
| gathered, eight | 25,374 | 17,400 to 18,200 | 19,424 |
| gathered, fourteen | 25,902 | 17,900 to 18,700 | 19,808 |
| a read each, two keys | 3,620.5 | 3,120 to 3,170 | 4,315 |
| lines, gathered, two keys | 260 | 215 to 220 | 182 |
| lines, a read each, two keys | 222 | 178 to 182 | 217 to 219 |

It is not the 80 a name kept would cost, and the lines of the gathered cells are not won by it. What is left of them is
not the naming's alone: the compares of a record's front (`memcmp`, `FrameRepeat::turned`, 7 lines, 101 instructions a message) and the
turn behind the read (`turn_marked`, 15.5). A build with threads tells a key it has not kept by the same way, for its first message.

A build that counts each record lent, or whose samples name the frame they lie in, now hands its repeats as every other does
(`LentWalk::lends_repeats`), and the condition that kept it from them is deleted. A Push the host hands is counted by the walk behind it, off
its own body, as one the walk lends is (`count_known`); the host is told the frame and names each payload as its range of it
(`SampleRef::lie_in`), so a callback that keeps one takes a reference and copies nothing. The count is a second read of the record,
with nothing of the session held, in such a build alone; the others are handed a type of no size for the frame.

Read at `641851fe772` over main `6d048604573f`, instructions of a turn, twenty link orders **M**. The profile's peers share the ids of
their keys; the comparison is with zenoh-pico's:

| cell | threads, default | threads, profile | one thread, default | one thread, profile | against |
|---|---:|---:|---:|---:|---:|
| receive-gathered-keys-2 | 15,686 | 15,686 | 19,721 | - | 19,040 |
| receive-gathered-keys-8 | 26,695 to 15,686 | 68,031 to 15,686 | 19,721 | 65,535 to 72,785 | 21,361 with threads, 19,424 in one |
| receive-keys-8 | 3,921 to 3,232 | 6,505 to 3,232 | - | 6,019 to 6,474 | 3,755 with threads |
| cells lost, of 71 | 16 to 0 | 16 to 0 | 8 to 6 | 16 to 16 | |

With threads it is won by more than was estimated. In one thread it is not: the default's six cells miss by 297 to 681, of which
`name_repeat` is 259 a message where 90 was estimated, and the compares of the fronts 71. In the profile the row of a shared id holds
no plan, so each message matches its key against every row, and the split of `name_repeat` adds a second body to it. The next step is the
names kept in one thread as well.

The room of the names, by link:

| bytes of a link's kept Pushes | |
|---|---:|
| before 9.7: four Pushes, each with its key | 504 |
| at 9.7: one | 144 |
| now: one, sixteen names of 6 B, 256 B of text | 504 |

Sixteen and 256 follow from the widths: a name tells its text's place and length by a byte each, which is 256 places, and sixteen ids that follow
each other take a place each by their low bits. Past either the key is told under the lock again, at 9.7's cost, and answered the same:

- of ids that share their low four bits, the last alone is kept, so two of them in turn cost 811 a message;
- the longest key a kept Push has room for is 86 B, of which two are kept; three or more so long in turn cost 811 a message, each, and
  put out the shorter names their texts are written over, which are told again once;
- a longer key is never kept, and its messages are read whole, as before.

### 9.9 One thread: a changed key asked once, and a listed id kept by its place (ST-RX3-17a, 17b, made)

The two forms of one thread lose for two reasons, and neither is answered by a name kept for every id:

- the default's six cells miss by 297 to 681 a turn of sixteen messages (section 9.8), 19 to 43 instructions a message;
- the profile's forty miss because its ids are of the list a session is handed at its open (`shared-key-ids`), which no alias's row and
  so no plan names: each message matches its key's text against each subscription (4,549 instructions a message **M**).

17a. A record on another key was compared with the one before it four times: by the stretch it ends (`FrameRepeat::next`), by the front
alone (`FrameRepeat::turned`, which read a record of another body's header on), by the run (`RepeatedPush::repeated_by`) and by the
naming, whose compare of the extensions is of none in most. `turned` is deleted: a stretch ends where a record begins otherwise, and
the run reads it as it reads the first of a frame, on the same call. The naming compares extensions only where there are some.

| one message on another key, one thread | instructions **E** |
|---|---:|
| `turned`: the call, its compare | 45 to 55 |
| the compare of no extension | 15 to 20 |
| off each of the default's gathered turns, of 16 | 960 to 1,200 |

What it costs: records of one key whose bodies' headers or encodings differ in turn enter a delivery each, where one was entered for the
frame: about 80 to 150 instructions a message **E** in place of the 60 `turned` cost. Their first compare and their naming are not
made, so such a message stands below one on another key, which is the dearer of the two and what the cells of the table measure. The
cell to read it by is a gathered turn of one key whose puts and deletions take turns; none is among the 71.

17b. For the ids of a list every node holds, the one a session is handed at its open and the build's own (`static-key-ids`), a link of
one thread keeps no text and no id: the list's entry holds both and keeps its place for as long as the list is held. Sixteen places of an
entry and of a row, 3 B each, name the key and its row in one look and one compare (`PlacedNames`). A name is learned in the hold
that found its row, where a key told by the id reached one row alone, and stands on what the names of 9.8 stand on. A declared id has
its plan in the peer's alias's row, so none is kept of it, and a build of neither list keeps none.

The names of 9.8 (`KeptNames`), which read any id, win these cells with threads. One thread does not take them as they are: they hold the
texts, 360 B a link, and learn a declared id too, which its plan names already. Built so for a measurement (80d6e323d08), they gave the
figures below, which are not those of the places.

| the profile's cells, one thread | before **M** | names of any id **M** | target **M** |
|---|---:|---:|---:|
| a read each, instructions | 6,795 | 3,077 | 4,232 |
| the same beside a wildcard | 5,104 | 3,077 | 4,444 |
| gathered, instructions | 73,890 | 14,412 | 17,774 |
| the same beside a wildcard | 46,838 | 14,412 | 21,140 |
| gathered, L1 misses | 291 | 180 to 185 | 175.5, 176.9, 185.8, 197.8 |

Whether a link keeps any name is read once a frame, off its sixteen places: a session with no list keeps none ever, and asked of each
message it cost the default's gathered cells 557 instructions a turn of sixteen (**M**, 821b84416b7), two of which the default had won
by 439. What is left to it is a test a message and one at each row told, about 70 a turn (**E**). A name learned in a frame is known
from the next on.

RAM, a link of one thread on 64 bits: what is kept of its Pushes was 120 B and is 160 (**M**): the names are 48, and the length of the
kept Push's room, told by where its front ends, is 8 less, in every build that hands runs. A list laid in one block is to take 72 B
less a list (**E**, another step's), and sessions opened with one list share it: it repays the first link alone, and nothing where the
list lies in an arena of the build's own size. The query plane's address is gone from each link's records, 8 B. So 32 a link are owed,
which section 9.12 repays. The count of the rows' moves stays a word: it tells whether the row pointed at still stands, and a narrower one would come round.

### 9.10 One thread: a declared id kept as a listed one is (ST-RX3-17c)

A declared id's plan names its row, but reading it is the whole of `name_repeat`: the parts resolved, the peer's class and link read, the
plan judged against the rows' count, the row asked whether it hears. 259 instructions a message **M** (section 9.8), of which a name that
stands leaves the hold, one look for the text and the row by its place.

So the place of a name says one more thing, in the high bit of its row's byte: that it is the declared id itself and not a place of a
list. The text is still not kept: it is read off the peer's row of the id in the hold that begins the call (`declared_key`). A name is
learned where the plan named one row and its call began, and stands on what the others stand on: a declaration, an undeclaration, any
record that is no Push and any move of the rows forget it. The row's byte tells 127 places in place of 256; a row past them has
no name kept and is read by its plan, as before. RAM: none.

| the default's cells, one thread, a gathered turn of sixteen | at 17b **M** | here **E** | target **M** |
|---|---:|---:|---:|
| instructions | 18,488 | 16,500 | 19,040 to 19,808 |
| L1 misses | 220 to 230 | 210 to 220 | 179 to 197 |

It does not win the lines alone. The rest is of the bodies every received message passes, named in the register's row of the step.
Read at `bf85ecadf2c`, one link order **M**: 16,005 instructions and 192.0 lines missed against 19,040 and 179.0 with two keys.

### 9.11 One thread: one body reads a stretch, and one call hands it (ST-RX3-17d)

A turn of sixteen steps on 272 lines and misses 70 of a hundred of them **M**, so a line less in what runs is most of a miss less. Two
bodies of the hand-out were laid twice or apart for no reason of what they do.

- A stretch's first Push was read by `RepeatedPush::first` and each behind it by `FrameRepeat::next`, each with the whole read of what a
  repeat says of its own. Now the stretch writes its first sample too: `SampleCallback::hand_each` is given a sample that says the key,
  and asks `next` before each call. What is written from the first record is its header and its encoding alone
  (`RepeatedPush::reads`). A stretch cut before its first hands nothing, and the read of the whole Push goes on from there.
- `OneThreadDeliveries::within` called what it runs from two places, inside a delivery and outside one, so the hand-out stood as a body of
  its own. It has one call, told which of the two it is.

A let-go owed as a stretch begins still has one Push to a delivery: such a stretch is handed by a cold body, with a side
subscription's and a shared machine's, and cut after its first. RAM: none.

| a gathered turn of sixteen, one thread | here **E** |
|---|---:|
| L1 misses, the read | -2 |
| L1 misses, the hand-out | -2 |
| instructions | 0 to +16: the count is asked of the first too |

### 9.12 One thread: the names lie in the room of the Push kept (ST-RX3-17h, made)

What holds the 32 B a link still owed (section 9.9) is one field, `PushRepeats::names`: 48 B of names, less the 8 of the room's length and
the 8 of the query plane's address, both gone on main. Kept once a session the names would cost 16 a link less and 48 to 56 a session
more, so a session of one link would owe as before. They are laid in bytes the link holds and seldom reads instead: the room of the Push
kept is 88 B for its key and its front, and a key named by an id has a front of 2 to 6 B.

**The layout.** The room is 104 B, and its last 48 are the names' for as long as the key and the front end by its first 56:

| line | bytes | what |
|---|---:|---|
| 1 | 8 | what is said of the Push kept: where its front lies, the lengths, the channel, the priority, the QoS |
| 1 | 56 | its key and its front |
| 2 | 48 | the names, or the rest of a longer key and front |
| 2 | 16 | the row reached and the count it was reached at |

**Why 56.** A record is compared with what is said, the key and the front alone. With the 8 of the first they fill one line of 64, and what
finds another key's row fills the next. The bound is the line's, taken from no scene's keys. The two lines are two only where the struct
begins on one: nothing aligns it, as an alignment would pad each link's row, and what that costs is to be measured.

| a link of one thread, 64 bits | B |
|---|---:|
| before 17b, with the plane's address | 120 + 8 |
| main | 160 |
| here **E** | 128 |

So the debt is repaid whole, by the first link and by each after it, and nothing is kept once a session.

**A longer key is slower and never wrong.** No flag says whose the last 48 are: where the front ends does (`front_at + front_len`), which
the room's length was dropped for already. One body moves that end, `RepeatedPush::rename`, so the rule stands in one place:

| the end was | the end becomes | what `rename` does with the 48 |
|---|---|---|
| at most 56 | at most 56 | nothing: the names stand |
| at most 56 | past 56 | writes over them; none is kept or read while the end lies there |
| past 56 | at most 56 | says none of each, so that no byte of a text is read as a name |
| any | past 104 | nothing, as now: the Push kept stands, and its names with it |

A key past the bound is read by its plan, or for a listed id matched against the subscriptions, at each message on another key: what every
key cost before 17b. A stretch on one long key asks for no name and costs what it does now. A key of 89 B or more, which no room held, is kept
up to 104. What is lost is the names of keys of about 51 to 82 B, which 17b and 17c gave them; no scene measured holds one.

**The bodies.**

- `RepeatedPush` is told the size of its room and of what may lie at its end: 104 and 48 where the names are placed, 88 and none in every
  other build, whose code and bytes stay as they are. It lends the 48 where the end lets it (`beside`, `beside_mut`) and knows nothing of names.
- `PlacedNames` is a view of those 48 bytes in place of a struct that owns them, places first and rows behind, each place two bytes read
  without an alignment. A place is kept as what it is short of 65,535, so none is zeros: a link's record is made of zeros as before, and
  `rename` says none with no knowledge of a name.
- `PushRepeats::forget` puts out the names only where the end lets it: past it they are none, and the bytes are the front's, which stands.
- A name is what was found of it in the hold (`PlacedName`), written by `reached_alone` once the key is borrowed out of the room no more.
  `PlacedNames::keep` and `keep_declared` become one that writes it, and `PushRepeats::names` goes.

**One body finds the row alone.** A key with a plan of one row was begun by `begin_alone`, and every other by `hand_named`, which laid the
room of eight calls, walked every row, and learned after it that one alone was reached. The place of that row was then found by a second
walk of the rows, `learn_name` in one thread and `keep_name`, under a second reading of the lists, where a read team's threads read them.

| what | how |
|---|---|
| the row alone, with no plan | `PinnedFanOut::alone`: a walk that ends at the second row reached, over the tables' rows and over those told to a read team alike |
| its place | what that walk answers; the lists find a row by its place in the table (`Reading::row_of`), so no place of a list is kept |
| several rows, or none | `hand_named`, which walks from the first of them on, or no row again where the first walk passed them all |
| deleted | `learn_name`, `keep_name`, the arm of `hand_named` for a row alone, the count `pin_told` answered for it |

A key several rows hear walks the rows between the first and the second twice. A name of a read team's is of a row in the first 256 places
of the table, where it was of the first 256 subscribers.

**What it costs.** Two compares of an end with 56 at each key told, 32 to 48 instructions a turn of sixteen keys that take turns **E**, and
one at each frame that asks for a name. Data lines are one less a turn where the struct begins on a line **E**.

**Its tests**, each with the change that turns it red:

| what is asked | red on |
|---|---|
| a key and front of 56 keeps its names, one of 57 keeps none: the same Pushes, rows and order from both, by the engine | the bound moved by one either way |
| from a key past the bound back to a short one, no name is read, with a text whose bytes would be a name of an id the peer then sends | the 48 left as the text wrote them |
| a record that is no Push behind a key past the bound: the front stands and the Push is known again | names put out over the front |
| a key past the room leaves the Push kept and every name | the end moved, or the 48 written, before the room is known to hold the key |
| long and short keys taking turns are each heard on their own key and row | a name read while the end lies past the bound |
| what a link keeps is 128 B with the names and as now without | a field beside the room |

`keys_named_by_ids_take_turns_with_no_take_of_the_sessions_lock` has four keys of 80 B that keep their names today: with this step they are
told at each turn, and its counts for one thread say so. The time of a key just within the bound and of one just past it is to be measured apart.

## 10. A token received that none can hear (TK-1)

A peer's token was taken by one way whoever stood: its news was written, a text of its key among it, a second hold of the
session was taken for the hand-out, and the rows were walked for the liveliness subscribers it reaches. In a session that
keeps no liveliness subscriber all three were for nobody. The token itself has to be kept all the same: a subscriber with
history is handed the tokens alive as it declares, and one without hears each of them go.

The tables count their liveliness subscribers as they count their tokens, where a row is kept and where it goes
(`count_kind`), and say whether one stands (`SessionTables::hears_tokens`). The question is asked once, under the hold the
token is bound in. With none, the bind is all that is done: no news is written, the token lends nothing, and its record
ends in the hold it was taken in, as every other declaration's does. A subscriber that declares between two tokens takes
the same hold, so it finds a token bound or hears it, and never neither.

A token that answers a pending liveliness get is read before the question and is the get's, whoever hears.

| case | with a liveliness subscriber | with none |
|---|---|---|
| a new token | bound, news, one walk | bound |
| a held token's repeat | nothing | nothing |
| a retraction | unbound, news, one walk | unbound |
| a token refused for want of room | refused, and told as missed where the build tells it | the same |
| a token that answers a get | the get's | the get's |

The count would have grown the tables by 8 bytes. The bounds beside it are of rows, which are no more than a table's most,
and are kept in sixteen bits: the tables of the default form with zenoh-pico's calls are 216 bytes on 64 bits, 280 before,
read by the compiler at 31adb8c0c63.

Estimated from the measuring lane's tables of da8726c649a for a token declared to two sessions that keep no liveliness
subscriber: 41 L1 lines and 540 instructions less in the build of one thread, 47 lines and 640 instructions less with
threads. It wins none of the cells alone. The cells of a session with a liveliness subscriber keep the way they had.

No body is deleted. What is left out is the news, the second hold and the walk, where none can hear.

The step itself is not measured.

## 11. A word of the time base that wakes what is linked and reads nothing for it (CLK-1)

A program that supplies its own clock tells the session that the time moved (`zext_time_base_advanced`), once a pass. The
engine reads the program's clock once in the turn that follows, and the reference reads it as often. The word read it once
more, ahead of everything, to know which waits had come due; and an engine the program steps links no wait, only the watch
of each session, whose wake compares no deadline. The word then built a batch of sixteen wakers on the stack to wake one.

| | before | now |
|---|---|---|
| a word, no wait linked | reads the clock, enters the section, walks the watches into a batch, wakes the batch | enters the section, wakes each watch as it is reached |
| a word, a wait linked | the same, and under the lock takes the waits due into the batch | reads the clock ahead of the section, then under the lock takes one wait due at a time |
| a watch unlinked from inside a wake | the batch held a clone, and the word looked for its place again | the unlink moves the word's place on |
| a word told from inside a wake | wakes every watch, and the outer word those it had not | the same; the outer word finds none left |

The count of the waits linked and of the words begun is one atomic word, so the word that raises the second reads the first
in the same step, and a wait linked after it reads the time the word tells. The reading is taken ahead of the section and
not inside it: a program's read that takes a lock of its own is not waited for by a thread that wants the section.

A watch has no deadline and keeps none, 8 bytes less a session. The place of the word in the list lies in the time base, in
the room its section gave back by counting its depth and its waiters in 32 bits: the storage a program gives is as large.

Deleted: `WAKE_BATCH`, `WakeBatch` with its drop, `take_watches`, `link_watch`, `Links` and `NO_WORD`.

Read by the measuring lane at 910381078ca, a subscriber declared to a session with a liveliness subscriber, with threads:
`TimeBase::wake` 113 instructions on 9 lines, its caller 27 on 2, the program's read 18 on 1, a reading of the time base 42
on 2. Estimated now: about 65 instructions and 6 lines less. Only the cells whose program tells the word are moved.

The step itself is not measured.

## 12. A question answered no is asked where it stands (EO-1)

A message received passes five bodies whose whole work, where nothing is owed, is one comparison: each costs its call, its
entry and the line it lies on. The table of the lines a declared token runs has them at one or two lines each.

| the question | asked now | the answer yes |
|---|---|---|
| does a table method leave a close, a drain or a wake due (`AppTransport::perform`) | in the caller | `perform_due`, cold |
| did this hold end a get (`SessionTables::take_ended_gets`) | in the caller | `claim_ended_gets` |
| is a matching listener owed its verdict (`tell_matching`) | in the caller | `tell_owed_matching`, cold |
| is the reader's seat free (`ReaderSeat::sit`), one thread | in the caller: a word read and written | the same |
| the session's hold taken again (`DirectSink::take_session`), one thread | in the caller | the same |

With threads the last two keep their one body: there a sit is an exchange, and a take one of two.

The watch over what the peers declared, and the question whether a face may owe an answer it put off, were read for the
same and left: the first has more than a comparison to it, the second is in its caller already.

Estimated at 8 L1 lines less for a message received in the build of one thread. The images may move by a call's bytes at
each caller, either way. The step itself is not measured.

## 13. The faces owed, walked once (ST-RX3-LK2)

What a session owes its faces was found by three bodies and judged by two: `owing_changes` walked the marked faces and asked
each whether it is owed, `owing_faces` walked that answer again to take out those that wait for their replay's turn, and
`tell_owed` asked the question a face at a time before it called `tell_owing`.

| | before | now |
|---|---|---|
| the reader's walk (`owing_faces`) | the marked faces, then those found | the marked faces, each judged owed and waiting where it is met |
| an operation's (`tell_owed_faces`) | the set of the owed joined with the set held back, then both asked of each face | the marked faces told, then those held back sent their message |
| one face told (`tell_owed`) | a question in line and `tell_owing` behind it | one body that asks first |

A face owed something behind one held back is told before that one's message leaves: each face keeps its own order, and
faces have none between them.

Deleted: `owing_changes`, `tell_owing`, the wrapper in line, `FaceBits::join`.

Estimated at 3 to 5 L1 lines less for an open, from a trace of 065e639af00 whose three bodies touch 13. Not measured.

## 14. What the start of an accepted link reads twice (UP-1)

The first turns of a session that listens and takes one link, in the build of one thread, from the same trace.

| the body | lines first touched | what it did again | now |
|---|---:|---|---|
| `refuse_unplaced` | 8 | the walk that took the last link its handshakes admit went round once more, into the cold body that takes a connection to close it, and asked ports the session had just held | the walk ends once the ports are held and none owes its open an answer |
| `listen_row` | 27 | room for a named host's addresses was written before the endpoint was read, and an address went through the loop over them | an address is listened on at once; the room is written for a name |
| `refuse_stated_options` | in `listen_row` | the endpoint was read whole again to find no option in it | an endpoint with no config is not read |
| `socket_of` | 12 | two searches of its own for the separators of the program's locator | the core's one search |

A port whose open is under way or refused is still walked while the ports are held, so its answer waits for no handshake.

Estimated at 16 to 25 L1 lines less for the first link taken. Not measured.
