# The walk of a frame whose Push repeats one: B1

A link's read knows the last Pushes it handed by their bytes (`push/repeats.rs`) and hands a repeat of one
from there. It still reaches that hand through the walk of any record, so one repeated Push pays for a
cursor, a consumer and an end that only the other records use. This note counts that and says what goes.

M is measured, D derived from machine code, E an estimate.

## 1. What one message costs in `DirectSink::walk_lent`

A link's read of one Put of 8 B that repeats the one kept in the first place, handed to one C callback.
Read off the release build of the threaded pico library at `a8cac6893a1`, along the path that message takes
(D). The sum is 421 where the simulator counts 420 (M, at `12b9af43127`), callees left out of both.

| part | instructions | stores to the stack or a row | bytes of code | after B1 (E) |
|---|---:|---:|---:|---:|
| entry, the consumer and the cursor made | 52 | 23 | 258 | 16 |
| the record at the front: its kind, what is asked before it | 27 | 0 | 117 | 4 |
| the gate: is a judge or a hold there | 4 | 1 | 20 | 4 |
| **addresses in the four kept Pushes, made and stored before any is compared** | 36 | 18 | 217 | 6 |
| what the run stands on: open, rows unmoved | 11 | 2 | 66 | 11 |
| the compare with the kept Push and the payload's length | 46 | 5 | 217 | 28 |
| the call begun on the row | 33 | 4 | 159 | 30 |
| the buffer's cell | 33 | 0 | 145 | 33 |
| the sample written | 33 | 20 | 237 | 25 |
| is a side or a column there | 7 | 2 | 33 | 7 |
| the delivery begun | 24 | 5 | 116 | 22 |
| the C callback called | 32 | 2 | 164 | 30 |
| the delivery ended, and what a call lost read back | 18 | 1 | 90 | 9 |
| the walk told how far it went, the cursor moved | 22 | 3 | 102 | 3 |
| the walk's end: its answer, the run ended | 53 | 6 | 215 | 30 |
| a call to the hand, of its own frame | 0 | 0 | 0 | 14 |
| **sum** | **431** | **92** | **2,156** | **272** |

- **Measured, the step gives a third of what the last column says.** A message received, several threads, the hand
  of repeats on (M):

  | from | to | what is between | 8 B | 64 B | 1,024 B | stack of the second session |
  |---|---|---|---:|---:|---:|---:|
  | `3277bf771a9` | `b7a192b1ba8` | the walk's hand made in place, another step | 3,825 to 3,744 | 3,847 to 3,766 | 4,110 to 4,032 | 9,160 to 8,712 |
  | `b7a192b1ba8` | `a14e03454ca` | **this step**, with S2Q-1g and main | 3,744 to 3,697 | 3,766 to 3,719 | 4,032 to 3,979 | 8,712 to 8,488 |
  | `a14e03454ca` | `4805007fc9c` | the payload's buffer named, another step | 3,697 to 3,666 | 3,719 to 3,688 | 3,979 to 3,946 | 8,488 to 8,488 |

  The table above was read off code older than the first row, which had taken 81 from the same walk before this
  step was measured. That the two counted the same instructions twice is a reading and not a measurement: no count
  by function stands for these tips, and what S2Q-1g gave of the 47 is not read apart.
- The table counts the cell whole, 10 more than the 421 above, whose path stopped at the division.
- **The addresses stand there because the search is unrolled**: `find` over four places is compiled as four
  bodies, each with its compare and its length's read, and what they share is made before the first.
- **The sample is written once already.** The second copy in that code is on the path of an advanced
  subscriber's Rust callback, for one that hides a timestamp, and no C callback takes it.
- **S2Q-1g, which this step stands on, took a copy of the frame's facts off the entry** (about 10 of the 52, D
  by its source). It is in the 52 and not a gain of this step.

## 2. The form

```text
DirectSink::walk_lent
    the front of the payload is a Push and the walk lends repeats
        take_repeats, in a frame of its own: every repeat at the front handed
    nothing is left: the frame's end, and the answer
    else: the walk of any record, from there on
```

1. The question the walk asks before its first record moves in front of the walk. A frame of repeats alone
   makes no cursor and no consumer.
2. The search is one body over the places, not four. The addresses are made of the place that matched.
3. The hand stands in a frame of its own, which is gone before the walk of any other record begins, so a
   Declare's chain does not stand on it: about 660 B of `walk_lent`'s 1,056 (`decl-receive.md` 5.5).

Point 3 is what the receive lane has as a step of its own; the two are one change of one body.

What must stay as it is: a record after a run of repeats is asked for as one that follows
(`takes_another`), a frame with a repeat is no empty frame, `end_records` runs once, a run ends before any
other record is read, and a Push read alone is still followed by the question of the ones after it.

## 3. What is deleted

| body | why it goes |
|---|---|
| three of the four compiled bodies of `PushRepeats::find`, and of the length's read in each | one body over the places, out of line |
| `Found`, the copy of a kept Push's four parts that `find` answered by | it answers the kept Push where it is kept |

`Knows` with its two forms stays, and so does the question in `hand_records`: a walk asks again after each
Push it read alone, by the same loop. The answer in front is carried to the walk behind it, which does not ask
a second time of the same record (`KnowsRepeats`).

## 4. Bytes

| image | now | after (E) |
|---|---|---|
| nostd, pdef, api | built without the hand of repeats: `walk_lent` is 150 to 189 instructions there (M) | 0, or less by the walk's flag |
| the threaded library | `walk_lent` about 8,000 B (D) | 900 to 1,200 less, by the three bodies |

RAM 0: no field is added.

## 5. What this does not reach

- **159 instructions, not the 252 it was asked for**, and 148 of them this step's: the sample's write and the
  delivery's begin are 11 of the table's, and belong to the step that hands a sample. What is left is work
  the message needs or that belongs to another row: the call begun and ended on the row, the cell, the delivery and the C call.
- **A line of code no longer passed is a miss less.** Read over twenty layouts and against a cache with no
  conflicts (M, the measuring lane), what a message misses is what does not fit, not what collides. So a line this
  walk stops reading counts for one: the path touches 45 of them (M) and 26 to 29 after it (E). One layout tells
  nothing of a step, its spread is 10; a step is judged on instructions, and the lines over twenty.
- Where the hand of repeats is taken the mark is met with this step and the payload's buffer named beside it, at
  `4805007fc9c`: 221.5 misses a message of 8 B where the reference has 242.6, 222.9 to 244.4 at 64 B, 237.5 to
  269.6 at 1,024 B (M); without the two, at `22299b8a538`, all three were lost. What each of them gave was not
  read apart. With one of the two linkers the room at 8 B is 1.3. Where the hand is not taken a message misses 382 (M), which is the read's path and
  not this step's.
- The cell's 33 are a division by a number that is one of a pool's constants, asked once a frame. It is the
  sample's row, not this one.
- None of it is measured. The figures of the forms after are estimates by the part, off code that exists.

## 6. The walk around the unit: B3

`Session::walk_read` and `RowRx::take_held`, once a walk. Read off the same build, along the walk that takes
one unit and finds nothing more held (D); a compiler's copy routine is counted at 18 (E).

| part | instructions | stores | after B3 (E) |
|---|---:|---:|---:|
| `walk_read`: entry and exit | 24 | 2 | 24 |
| the hand made | 28 | 19 | 28 |
| the receive's pair, the kind of input, the call | 13 | 2 | 13 |
| established and standing, asked before the unit and after it | 38 | 1 | 23 |
| whether it takes on | 5 | 0 | 5 |
| the hand given back by value, copied twice, and its end called | 52 (36 of them E) | 13 | 1, by the look's step (AO-rx-stack) and not by this one |
| `take_held`: entry and exit | 16 | 0 | 16 |
| the pump, the session's handle, the run's flag | 15 | 5 | 13 |
| the seven words the unit's closure is lent | 10 | 7 | 6 |
| the lend, the run's end, the answer | 15 | 3 | 15 |
| **sum** | **216** | **52** | **144**: 51 by the look's step, 21 by this one |

The build read here is older than the look's step, which ends the hand where it was made; what is left is
read again on a build that holds it before this step begins.

1. The state of the session is one byte (`session_actions.rs`), read twice before the unit, twice after it.
   One read before and one after answer `established` and `stands`.
2. The session's handle is copied out of the pump and lent by its copy's address. It is lent where it lies,
   if the borrow of the machine beside it allows it; read when the step is built.

What must stay: a walk ends its receive once, a unit that established the link or took it out of its
establishment is served after it, and a router's walk around the hand sees the same end.
