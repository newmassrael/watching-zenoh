# TLA+ model of the account a sender keeps of its receivers

Status: the account and its wire form are in `crates/wz-session-core/src/receiver_ledger.rs` (feature
`receiver-credit`); no link keeps one yet.

A sender learns today nothing of what its receivers have taken. On a link the values it wrote pile up
in two kernels, where none can be dropped any more; in a group, which sends no frame again, a
member's socket buffer is only a margin, and nodes that each put a large value at once can write more
than it holds before its reader wakes.

The protocol is one account with a row for each receiver: how far that receiver has let the sender
write. A link is the account with one row and a group the account with several, so the one module
here is run with one receiver and with two. The method is receiver-driven credit (Homa, SIGCOMM
2018), whose receiver is one; several receivers are what `KeepFloor` and `LeaveBehind` are for.
Leaving behind a receiver that is too slow is what TFMCC says of one (RFC 4654, section 3.3).

This directory has its own manifest, judged by `sce-codegen formal models` (SCE ADR 0146) as the
others of `docs/formal` are.

## 1. Files

| File | What it is |
|------|------------|
| `ReceiverLedger.tla` | The protocol: the senders, the receivers, their readers, the leases and the time, in ticks. Its head says what it keeps and what it takes as given. |
| `ReceiverLedger_link*.cfg` | One receiver: a link that loses control datagrams, a link that loses nothing, and two links of one node that divides what it takes in among them. |
| `ReceiverLedger.cfg`, `ReceiverLedger_no_loss.cfg`, `ReceiverLedger_live*.cfg` | Two receivers, waited for: healthy ones, and one that reads as it likes, or not at all, or dies. |
| `ReceiverLedger_count*.cfg` | A sender that waits for nobody and counts who is behind. |
| `ReceiverLedger_refuse*.cfg` | A sender that writes to none while one is behind: nothing is lost, and one that lives and reads no more holds the others for ever. |
| `ReceiverLedger_in_time*.cfg`, `ReceiverLedger_later*.cfg` | What is lost where a reader is late, with the wait and without it (section 4). |
| `ReceiverLedger_*_at_the_wait.cfg`, `ReceiverLedger_skip_loses.cfg`, `ReceiverLedger_past_of_each.cfg` | Violate: the bounds of what is kept. |
| `ReceiverLedger*_without_*.cfg`, `ReceiverLedger_ended_by_the_wait.cfg` | One part taken out each, or the fairness; the table below. |
| `models.json` | The manifest, in the format of SCE's `schemas/sce-formal-models.v1.schema.json`. |

## 2. What each part keeps

| Part | What it keeps | Without it TLC finds |
|------|---------------|----------------------|
| `Divide` | what a receiver lets all its senders have at once is within its buffer | the limits past the buffer (`Fits`); a frame lost at a receiver nobody left behind (`LossOnlyBehind`), and more lost than were written past it (`LostWithinPast`) |
| `KeepFloor` | each sender has a floor of its own at each receiver | a sender let write nothing by a receiver that let the other have all, which leaves that healthy receiver behind (`HealthyKept`); two senders each waiting for the receiver that let the other go on (`NotCrossed`) |
| `Retell` | a sender held, or that left a receiver behind, asks again | a healthy receiver left behind for one report lost (`HealthyKept`); one that reads again counted never again (`Back`). A link that loses nothing on its way does without it (`ReceiverLedger_link_stream.cfg`) |
| `LeaveBehind` | a receiver that used up the wait is waited for no more | a sender held for ever by a receiver that reads no more (`AllWritten`) |
| `MarkStands` | the wait starts again only when all that was written at its start is taken | a receiver that takes one frame at a time holding its sender past the wait (`StandsOnce`) |
| `LeaseEnds` | the row of a receiver that died ends with its lease | a sender that writes to none while one is behind held for ever by a dead one (`WrittenOnceRead`) |
| `LeaseOnly` | and with nothing else: a receiver left behind keeps its row | one that reads again counted never again (`Back`) |

## 3. When a healthy receiver is never left behind

With `Late` the most a healthy reader is late, both flights in it, `AskEvery` the time between two
asks and `Losses` the control datagrams lost, it is enough that

    (Losses + 1) * Late + Losses * AskEvery < Wait

Each datagram lost costs the time to the next ask and the reader's lateness once more. With none lost
it is `Late < Wait`. At equality TLC finds a healthy receiver left behind, in the two configurations
named for it. Under that bound nothing is lost at any buffer, however fast the senders are, since
`LossOnlyBehind` holds.

## 4. When a reader is later than the wait

No host promises a bound of `Late` to a thread of ordinary priority, so a receiver that is well can
be left behind. What is written past it still comes to its buffer, and is lost only where that is
full:

| The sender | Enough for nothing to be lost |
|------------|-------------------------------|
| waits for nobody, as today | `Pace * Late` within the buffer, every frame of a burst counted |
| waits, and the reader is late by less than the wait | nothing more: `ReceiverLedger_in_time.cfg` holds with a buffer that loses a frame where nobody waits |
| waits, and the reader is later than the wait | `Pace * Late + Lane` within the buffer: what had waited at the sender comes at once when it goes on |

So the wait is not better in every case. With a reader later than the wait and a buffer between the
two bounds it loses what a sender that never waits does not (`ReceiverLedger_later_backlog.cfg`
beside `ReceiverLedger_later_no_wait.cfg`), and what makes the difference is how much may wait at
the sender, which is a setting of the sender. With no such limit what waits can grow with every hold that ends
just before the wait does: with `Late` 2, `Wait` 2 and `Pace` 2, one receiver and a run of 20 frames,
a buffer of 14 lost one.

A receiver left behind is counted again by its first report whose limit covers what the sender has
written. What was written past a receiver and what was lost at it are two numbers: the first is the
sender's, the second the receiver's, and they agree only in that the second is never more than the
first over all the senders together.

## 5. Not modelled

A node that says no limit: it is not counted, and what it sends unasked can fill a receiver's buffer.
A node hearing its own frames, which take of its own buffer. The beat a report goes at where no
sender asks. The limits' sizes beyond that they fit: every split a receiver could choose is a step
here. Frames lost on the wire. A receiver that joins late. A sender that never runs out of frames,
which a receiver left behind catches only if a limit it says covers what is written while the report
is on its way. A call made inside a callback, whose thread is the one that reads. How long `Late` is
on a host, which is measured and not modelled.
