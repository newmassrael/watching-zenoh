# TLA+ model of when a frame takes its sequence number

Status: the protocol of the send lane's first step, 2026-12-31. Not judged by TLC yet: `models.json`
gives no count of states, which the first judged run records.

A frame used to take its number as its sender wrote it into the link's ring. A frame that has a
number can be neither dropped nor put behind another, since its peer would see a gap: so whatever
waits on a link waits for good. Here the sender leaves a gap where the number goes, and the writer of
the link takes the number as it takes the record up. What is given up before that had no number, and
nobody has to be told.

## 1. Files

| File | What it is |
|------|------------|
| `FrameNumbers.tla` | The protocol: the records that wait on each link, the record in each writer's hand, one count a channel. Its head says what it keeps and what it takes as given. |
| `FrameNumbers*.cfg` | An aggregate of two links with two channels and with one, and one link: no violation. One configuration for each part taken out. |
| `models.json` | The manifest, in the format of SCE's `schemas/sce-formal-models.v1.schema.json`. |

## 2. What each part keeps

| Part | What it keeps | Without it TLC must find |
|------|---------------|--------------------------|
| `AtWrite` | what is given up while it waits takes no number | a gap on one link (`NoHole`) |
| `GiveBack` | a frame the link took nothing of, dropped, leaves its number to the next | a gap on one link (`NoHole`) |
| `LastOnly` | a link that ended gives back no number another link went past | a number used twice (`Rises`), or one wider than its gap (`Fits`) |
| `SaidByWriter` | a KeepAlive said as an empty frame repeats the number that left last | an old number said (`SaysLast`) |
| `GapCountsWait`, `GapCountsHand` | the gap fits whatever number the record comes to take | a number longer than its gap (`Fits`) |
| `SayOnMany` out | such a KeepAlive is said on a session of one link alone | a number said on one link and given back by another that ended: the peer passes over the frame that takes it (`SaysLast`) |

## 3. The width of the gap

A number on the wire is one to nine bytes long, and its bytes are counted in the length of the frame,
which its sender must know. What can take a number before the record does is what waits on its
channel, and what can give one back is the record in the hand. So the gap is the widest of the count,
the count less what one record takes, and the count with all a link can hold added. The bytes the
number does not use are left in front of the frame, where the link's own framing goes: the frame's
first byte is moved up to the number, and nothing else moves.

## 4. Not modelled

The bytes, and the framing and the compression in front of them. How a link's writer is chosen and
handed on (its lane's word). A chain of fragments but for the number left out in front of the one
behind a chain that was cut. How long the ring of numbers is beyond that its widest width is longer
than all a link holds.
