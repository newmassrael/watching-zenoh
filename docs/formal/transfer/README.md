# The transfer protocol: a TLA+ model for SCE's formal judge

A promise, a protocol that refines it, and their configurations, in the form of
`docs/formal/README.md` (SCE ADR 0115: a promise module at level 1, a protocol at level 2, a
configuration per part that must fail without it, progress with the fairness it stands on). The
model is of the transfer endpoint (`crates/wz-app-schema/src/transfer_endpoint.rs`): the receiver's
place, as the machine `sources/session/transfer_receiving.scxml` and the host
`transfer_endpoint/receiving.rs` keep it, and one receiver's part of a message being sent
(`sources/session/transfer_peer.scxml`, the host `transfer_endpoint/sending.rs`).

Status, 2026-12-11: the first three runs found `NotHeldIsNot`, `ReleasedIsHeld` and
`NotHeldIsNot` again broken (below, Found), each fixed in the endpoint and the model. The run of
the fixed model, with TLC of tla2tools 932d35ec2b9f (`-workers 1 -deadlock`; exit 0 holds, 12 an
invariant violated, 13 a property violated), found each configuration as it expects:

| Configuration | Exit | States generated | Distinct states | Found |
|---|---|---|---|---|
| `TransferProtocol.cfg` | 0 | 1995975 | 261380 | no violation |
| `TransferProtocol_judges.cfg` | 0 | 2240330 | 298061 | no violation |
| `TransferProtocol_live.cfg` | 0 | 2240330 | 298061 | no violation |
| `TransferProtocol_live_without_fairness.cfg` | 13 | 275380 | 51487 | `TransferEnds` |
| `TransferProtocol_without_quiet_restart.cfg` | 12 | 99732 | 26792 | `ReleasedIsHeld` |
| `TransferProtocol_without_quiet_time.cfg` | 12 | 12722 | 3983 | `FailedNotReleased` |
| `TransferProtocol_without_remember_lost.cfg` | 12 | 6134 | 2156 | `FailedNotReleased` |

The states of a violating run are those TLC had found when it stopped, and depend on its workers.

The runs of "Each check has a run that fails it" below, and `Refines` in `TransferProtocol_live.cfg`,
were added on 2026-12-14 by following the model's steps by hand, and TLC has not run them yet.

## Files

| File | What it is |
|---|---|
| `TransferService.tla` | The promise: a message is handed to the receiving program whole at most once, and never after its sender was told it is not there; its sender is told one end of it, released only of a message handed over and not held only of one that was not. |
| `TransferProtocol.tla` | The protocol: the sender's messages one after another, an endpoint made again whose ids start over, the receiver's one place (free, receiving, judged, kept, returned, failed, lost), and a network that loses and reorders. Refines the promise (`Refines`) and states `AtMostOnce`, `OneMessage`, `ReleasedIsHeld`, `NotHeldIsNot`, `FailedNotReleased`, and the progress `TransferEnds` and `JudgingEnds` under `LiveSpec`. |
| `TransferProtocol.cfg`, `TransferProtocol_judges.cfg` | Hold: two messages of two pieces, two offers and two ends asked at most, an endpoint made again between them or not; the second with the receiving program judging each message. |
| `TransferProtocol_live.cfg` | Holds under `LiveSpec`: every message sent comes to an end, none is judged for ever; and `Refines`. |
| `TransferProtocol_live_without_fairness.cfg`, `TransferProtocol_live_without_fairness_judging.cfg` | Fail: `TransferEnds` and `JudgingEnds` without the fairness of `LiveSpec`. |
| `TransferProtocol_without_*.cfg` | One part taken out each; below. |
| `TransferProtocol_mutant_asks_past_max.cfg` | Fails: a mutant in place of one step; below. |

## Time, as the conditions it guarantees

The model counts no time. Each clock of the endpoint is written as the condition its time
guarantees under the lease contract, a message of a transfer arriving within the transfer's lease
or never:

- A place lingers (`LingerOver`) only once no word of the transfer it names is on its way and the
  sender of that message asks no more. The endpoint gets this from lingering twice the lease since
  the last word of the transfer it heard, however late the place came to linger (one failed when
  its lease ran out lingers from its last word, not from the failure), a sender asking its end for
  no longer than the lease after its last piece (`Endpoint::new` refuses `end_ms` times `ends`
  past `lease_ms`).
- An endpoint made again sends nothing, and takes nothing it hears, until no word on a former
  endpoint's transfer is on its way or held back by the receiver, and no place lingers on one
  (`QuietOver`). The endpoint gets this from a quiet time of three times the lease since it is
  first told the time: a word's way there, the longest a receiver holds a word back (its lease,
  which bounds the program's time to judge: `Endpoint::new` refuses a `decide_ms` or `judge_ms`
  past it), and the way back; a place stops lingering within it, twice the lease after a word that
  came within the first lease. `Options::continues` skips it where the program hands the new
  endpoint the former one's next id.

What the contract cannot hold, and the model does not claim: every word of a transfer from the last
one heard to an end asked late lost for longer than the place lingers, the end then answered by a
stranger as done; two sides whose leases differ where the protocol's offer states none, each then
counting its own; and a receiver whose `linger_ms` is longer than twice the lease, whose place on
a failed transfer outlasts the quiet time of a sender made again, that sender's offers under the id
going unanswered meanwhile as late ones.

What it costs, and the model shows: an offer of a message that comes after all its pieces, at a
place that holds the message, cannot be told from a sender made again offering another under the
id. The place answers the message's end no more while it holds it, and its sender is told the
end is unconfirmed.

## Each part has a configuration that fails without it

| Part (constant) | What it keeps | Without it TLC is to find | Promise |
|---|---|---|---|
| `RememberLost` | a failed transfer is remembered as lost while its place lingers, its end answered `not_held` | its end asked again answered by a stranger as done (`FailedNotReleased`) | broken |
| `QuietTime` | a place lingers until its transfer's words are all heard | the same, the place having stopped lingering early | broken |
| `QuietRestart` | an endpoint made again keeps its quiet time | the answer to the former endpoint's end taken for the new message's (`ReleasedIsHeld`) | broken |

The first piece of another message under the id of one a place holds renames the place, and the
other's end is then answered `not_held`. The model keeps it, as the endpoint does, but it is not a
part: a place offered again since its message was whole answers no end until a piece says which
message it is of, and that keeps what renaming kept before. Renaming makes that answer a definite
`not_held` where it would otherwise be none, the sender told the end is unconfirmed; and in a
protocol with no offer, which the model does not cover, it gives the other message a place of its
own.

## Each check has a run that fails it

SCE's judge refuses a check no run shows can fail. `ReleasedIsHeld` and `FailedNotReleased` fail in
the runs of the parts above; the others have each a run of their own:

| Check | Run | What breaks it | Promise |
|---|---|---|---|
| `OneMessage` | `TransferProtocol_without_quiet_restart_joined.cfg` | an endpoint made again offers under the former's id while the place still joins the former's message; its second piece, overtaking its first, completes it | broken |
| `AtMostOnce` | `TransferProtocol_without_quiet_restart_twice.cfg` | the same, and then the new message's first piece starts over, completed by the former's second: each is handed over twice | broken |
| `NotHeldIsNot` | `TransferProtocol_without_quiet_time_held.cfg` | a place forgets a message it handed over while an offer of it is on its way; the offer opens it again, and its end finds no piece | broken |
| `TypeOK` | `TransferProtocol_mutant_asks_past_max.cfg` | `GiveUpEndCountsAsk` in place of `GiveUpEnd`: an ask counted past the most it makes | kept: no step and no clause reads the count once the sender is done |
| `JudgingEnds` | `TransferProtocol_live_without_fairness_judging.cfg` | nothing in place: `Spec`, without the fairness of `LiveSpec` | kept: the promise is of safety |

A counterexample the model finds is first written as a deterministic test of the endpoint
(`crates/wz-app-schema/src/transfer_endpoint/tests.rs`, the simulated network `Net`), and then fixed.

## Found

| Property | What the model found | Test | Fix |
|---|---|---|---|
| `NotHeldIsNot` | an offer made again, its answer late; the end overtakes the pieces and finds one missing, the place fails and its sender is told `not_held`; the first piece then takes the failed transfer up again and the message is handed over | `a_piece_after_its_transfer_failed_takes_nothing_up_again`, `a_late_offer_of_a_failed_transfer_starts_nothing` | a place that remembers a failure takes nothing up again for a first piece or an offer under its id; a sender made again finds it free by its quiet time, a lingering place counting from its last word heard |
| `ReleasedIsHeld` | a sender made again offers under the id while the program still holds the former's message, its quiet time being over; the place answers the offer taken, the end overtakes the first piece and is answered as the message held | `an_end_after_an_offer_again_of_a_message_held_waits_for_a_piece` | a place offered again since its message was whole answers no end until a piece says which message it is of; an offer heard before it was whole is of it |
| `NotHeldIsNot` | a place that remembers a message there is given to a late offer of another; an offer of the first, sent before its first piece and late, then finds another place free and opens the message again there, and its end finds no piece and is answered `not_held` | `an_offer_of_a_message_whose_place_was_given_away_is_late_for_a_lease` | a place given to another remembers the message it held for a lease after the last word of it heard, and an offer of it then opens nothing (`gone`) |

Not modelled: a sender that gives a transfer up of its own, several receivers of one message, a
receiver with several places, a protocol with no offer, and the busy answer, which here is no
answer: the sender's asking again until it gives up comes to the same end.
