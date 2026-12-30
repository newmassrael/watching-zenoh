# TLA+ model of how a group's senders share a member's receive buffer

Status: design, 2026-12-31. No build holds code of this protocol; the model comes before it.

A group sends no frame again, so a member's socket buffer is only a margin: nodes that each put a
large value at once can write more than it holds before its reader wakes. The protocol lets each
member divide its buffer among the senders, and bounds how long a member that does not keep up holds
them. The method is receiver-driven credit (Homa, SIGCOMM 2018), whose receiver is one; a group has
several receivers, which is what `KeepFloor` and `LeaveBehind` are for. Leaving behind a receiver
that is too slow is what TFMCC says of one (RFC 4654, section 3.3).

This directory has its own manifest, judged by `sce-codegen formal models` (SCE ADR 0146) as the
others of `docs/formal` are.

## 1. Files

| File | What it is |
|------|------------|
| `GroupCredit.tla` | The protocol: the senders, the members, their readers and the time, in ticks. Its head says what it keeps and what it takes as given. |
| `GroupCredit.cfg`, `GroupCredit_no_loss.cfg` | Hold: two senders and two healthy members, one control datagram lost and none. |
| `GroupCredit_live.cfg`, `GroupCredit_live_two.cfg` | Hold under `LiveSpec`: a healthy member beside one that reads as it likes, or not at all, until it recovers; one sender with a loss, two with none. |
| `GroupCredit_late_at_the_wait.cfg`, `GroupCredit_loss_at_the_wait.cfg` | Violate `HealthyKept`: the wait at its bound and not above it (section 3). |
| `GroupCredit*_without_*.cfg` | One part taken out each, or the fairness; the table below. |
| `models.json` | The manifest, in the format of SCE's `schemas/sce-formal-models.v1.schema.json`. |

## 2. What each part keeps

| Part | What it keeps | Without it TLC finds |
|------|---------------|----------------------|
| `Divide` | what a member lets all its senders have at once is within its buffer | the limits past the buffer (`Fits`), and a frame lost at a member nobody left behind (`LossOnlyBehind`) |
| `KeepFloor` | each sender has a floor of its own at each member | a sender let write nothing by a member that let the other have all, which leaves that healthy member behind (`HealthyKept`); two senders each waiting for the member that let the other go on (`NotCrossed`) |
| `Retell` | a sender held, or that left a member behind, asks again | a healthy member left behind for one report lost (`HealthyKept`); one that reads again counted never again (`Back`) |
| `LeaveBehind` | a member that used up the wait is counted no more | a sender held for ever by a member that reads no more (`AllWritten`) |
| `MarkStands` | the wait starts again only when all that was written at its start is taken | a member that takes one frame at a time holding its sender past the wait (`StandsOnce`) |

## 3. When a healthy member is never left behind

With `Late` the most a healthy reader is late, both flights in it, `AskEvery` the time between two
asks and `Losses` the control datagrams lost, it is enough that

    (Losses + 1) * Late + Losses * AskEvery < Wait

Each datagram lost costs the time to the next ask and the reader's lateness once more. With none lost
it is `Late < Wait`. At equality TLC finds a healthy member left behind, in the two configurations
named for it. The bound was also run with one sender at nine settings of the three (`Late` and
`AskEvery` 1 to 3, `Losses` 1 and 2), each with the wait one tick above it, at it and one below:
above it every one held, below it every one failed, and at it two held (`Late` 1 with `AskEvery` 3
and one loss, or 2 and two), so there it asks one tick more than is needed.

## 4. Not modelled

A node that says no limit: it is not counted, and what it sends unasked can fill a member's buffer. A
node hearing its own frames, which take of its own buffer. The beat a report goes at where no sender
asks. The limits' sizes beyond that they fit: every split a member could choose is a step here.
Frames lost on the wire. A call made inside a callback, whose thread is the one that reads. How long
`Late` is on a host, which is measured and not modelled.
