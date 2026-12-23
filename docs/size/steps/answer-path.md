# Two values worked where they are kept: a link's owed answer and a Push's sample (replacement ST-5)

Status: ST-5e and ST-5i on their branch, 2026-12-23, lane `st5-1222`. The rest of what this lane
wrote for the stack of a query answered is another replacement's: S2 (`docs/size/steps/`
`session2-stack.md`) hands a Request once its frame's walk returned, by one body, and pins a walk's
rows a chunk at a time, so the steps of ST-5 that did the same (a to d, f, g, l to o) are not taken,
and its steps not written (h, j, k) are S2's or their own lane's to read again. The two kept here
touch no body of S2's. Figures are marked **M** where read off a built library.

## 1. How it was read

The multi-threaded form of the compared cell, release, fat LTO, one codegen unit, with its DWARF, at
tree `d0e4b33d7e`. A frame is its prologue (`push`es, `sub` of `rsp`) plus the return address, as
`stack_frame_gate.prologue_frames` reads one; its slots are the variables, inlined ones included,
whose DWARF location is `rsp`+N.

## 2. The frames

| frame | B **M** | what it holds |
|---|---:|---|
| `answer_under_place` | 1,856 | `OwedAnswers` 328 twice, taken out of the face's records by `mem::take` and written back; `OwedAnswer` 320 in four slots, moved through `Option`, `Cell` and a closure's environment |
| `lend_view` of a Push, as the walk of a frame lends it | 1,984 | `PinnedCalls` 816, `PushRead` 496, `SampleRef` 192 in three slots, `PinnedFanOut` 80 in two, `LentBody` 64, `FaceKept` 56 |

## 3. Why each holds what it holds

- **The owed answer by value.** The step that answers a peer's Interest took what the face owes and
  gave back what it owes after, so each layer between held one, with the 264 B buffer of its key.
- **The sample copied for each field.** The lend makes the sample; its payload's cell, its stamp and
  its link's peer were each set by building the sample again from the one before.

## 4. The steps

| step | change | deletes | read |
|---|---|---|---|
| ST-5e | the answer a link owes worked where its face's records keep it: lent to the step that writes it; an answer stopped for room written there (`OwedAnswer::keep_link`) | the `mem::take` of `OwedAnswers` and its write-back; `OwedAnswer::of` and its by-value `went` and `waiting_place`; the `Cell` a stopped answer was moved through | `answer_under_place` 1,856 to 288 **M** |
| ST-5i | a Push's sample worked where its lend wrote it, stamped by one body for the hand under the session's lock and the hand apart from it | the second and third `SampleRef` of a Push's lend; the copy of the apart hand's `FaceKept`; the stamp's second body | not read yet |

## 5. Completion

- the four images of the size verdict (nostd, pdef, api, ship) at or under the base over the two
  steps, and RAM not grown;
- both frames read again on the same form's library;
- none of the bodies section 4 deletes left; the tests of both paths green.
