---------------------------- MODULE TransferProtocol ----------------------------
(***************************************************************************)
(* How a sender and a receiver keep TransferService over a transfer        *)
(* protocol (level 2 of SCE ADR 0115, D2): the receiver's place, as the    *)
(* machine sources/session/transfer_receiving.scxml and the host           *)
(* crates/wz-app-schema/src/transfer_endpoint/receiving.rs keep it, and    *)
(* one receiver's part of a message being sent (transfer_peer.scxml, the   *)
(* host sending.rs beside it), over a network that loses and reorders.     *)
(*                                                                         *)
(* The sending program sends messages one after another. Within one        *)
(* endpoint each has an id of its own; an endpoint made again (Restart)    *)
(* counts its ids from the first again, so a message of the new endpoint   *)
(* has the id of one of the former's. The receiver has one place.          *)
(*                                                                         *)
(* Time is not counted; each clock is the condition the time it counts     *)
(* guarantees. A place lingers until no word of the transfer it names is   *)
(* on its way and its sender asks no more (twice the lease since the last  *)
(* word heard, Options::linger_ms). An endpoint made again sends nothing,  *)
(* and takes nothing it hears, until no word on a former endpoint's        *)
(* transfer is on its way or held back by the receiver, and no place       *)
(* lingers on one (three times the lease, Options::continues: a place      *)
(* lingers twice the lease from a word that came within the lease).        *)
(*                                                                         *)
(* Parts, each a constant a configuration sets FALSE and must fail without *)
(* (README.md says what each keeps):                                       *)
(*   RememberLost, QuietTime, QuietRestart.                                *)
(*                                                                         *)
(* Taken as given:                                                         *)
(*   A word of a transfer arrives within the lease or never: the clocks    *)
(*     above are the conditions it gives. The network neither duplicates   *)
(*     a word nor makes one up.                                            *)
(*   Every message has the size of the others, so an offer again under an  *)
(*     id is one of the same terms (Again::Same in offered_again).         *)
(*   A receiver busy with another transfer answers nothing here; its busy  *)
(*     answer and the sender's asking again come to the same end.          *)
(*   The sender gives no transfer up of its own, and a word it is told     *)
(*     after it is done is let go.                                         *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS
    MsgCount,     \* the messages the sending program sends, one after another
    Pieces,       \* the pieces of each
    MaxOffers,    \* how often an offer is made in all (Options::offers)
    MaxEnds,      \* how often the end is asked in all (Options::ends)
    Judges,       \* the receiving program judges each message received whole
    RememberLost, \* a failed transfer is remembered as lost while it lingers
    QuietTime,    \* a place lingers until its transfer's words are all heard
    QuietRestart  \* an endpoint made again keeps its quiet time

Msgs == 1..MsgCount
Ids == 1..MsgCount
Idx == 0..(Pieces - 1)
Kinds == {"offer", "piece", "end", "answer", "end_answer", "abort"}
ToReceiver == {"offer", "piece", "end"}
Results == {"none", "accepted", "notheld"}
Active == {"Offering", "Moving", "Asking"}
Lingering == {"Returned", "Lost"}
PlaceStates == {"Free", "Receiving", "Judging", "Kept", "Returned", "Failed", "Lost"}
SenderStates == {"Idle", "Offering", "Moving", "Asking", "Done"}
Outcomes == {"none", "released", "notheld", "unconfirmed", "unanswered", "aborted", "abandoned"}

\* A word on the network: its kind, the message it is of (a ghost: no side reads it), the id it
\* states, the piece it is, and what it answers.
Word(k, m, id, i, r) == [k |-> k, m |-> m, id |-> id, i |-> i, r |-> r]
Words == [k : Kinds, m : Msgs, id : Ids, i : Idx, r : Results]

VARIABLES
    sm,         \* the message being sent, 0 before the first
    sid,        \* its id
    first,      \* the first message of the endpoint that sends it
    sst,        \* where its receiver stands with it (transfer_peer)
    sent,       \* the pieces put
    offers,     \* the offers made
    asks,       \* the ends asked
    quiet,      \* the endpoint keeps its quiet time
    outcome,    \* outcome[m]: the end the sending program was told of m
    pst,        \* the state of the receiver's place
    pid,        \* the id of the transfer it names
    named,      \* a ghost: the message of the last offer it took
    arrived,    \* the pieces joined
    again,      \* the transfer was offered again
    renamed,    \* another message has taken its id
    from,       \* a ghost: the messages whose pieces were joined
    endAsked,   \* the end was asked while the program judges
    deliveries, \* a ghost: deliveries[m], how often m was handed to the program
    failed,     \* a ghost: the messages whose transfer the place failed
    mixed,      \* a ghost: a message handed over was joined of two
    gone,       \* a ghost: the message whose place was given to another, 0 before any
    net         \* the words on their way

sender == <<sm, sid, first, sst, sent, offers, asks, quiet, outcome>>
receiver == <<pst, pid, named, arrived, again, renamed, from, endAsked, deliveries, failed, mixed,
              gone>>
vars == <<sender, receiver, net>>

TypeOK ==
    /\ sm \in 0..MsgCount
    /\ sid \in 0..MsgCount
    /\ first \in 0..MsgCount
    /\ sst \in SenderStates
    /\ sent \in 0..Pieces
    /\ offers \in 0..MaxOffers
    /\ asks \in 0..MaxEnds
    /\ quiet \in BOOLEAN
    /\ outcome \in [Msgs -> Outcomes]
    /\ pst \in PlaceStates
    /\ pid \in 0..MsgCount
    /\ named \in 0..MsgCount
    /\ arrived \subseteq Idx
    /\ again \in BOOLEAN
    /\ renamed \in BOOLEAN
    /\ from \subseteq Msgs
    /\ endAsked \in BOOLEAN
    /\ deliveries \in [Msgs -> Nat]
    /\ failed \subseteq Msgs
    /\ mixed \in BOOLEAN
    /\ gone \in 0..MsgCount
    /\ net \subseteq Words

Init ==
    /\ sm = 0 /\ sid = 0 /\ first = 0 /\ sst = "Idle" /\ sent = 0 /\ offers = 0 /\ asks = 0
    /\ quiet = FALSE
    /\ outcome = [m \in Msgs |-> "none"]
    /\ pst = "Free" /\ pid = 0 /\ named = 0 /\ arrived = {} /\ again = FALSE
    /\ renamed = FALSE /\ from = {} /\ endAsked = FALSE
    /\ deliveries = [m \in Msgs |-> 0]
    /\ failed = {} /\ mixed = FALSE /\ gone = 0
    /\ net = {}

-----------------------------------------------------------------------------
\* The sender.

Begin(m, id, q) ==
    /\ sm' = m
    /\ sid' = id
    /\ sst' = "Offering"
    /\ sent' = 0
    /\ asks' = 0
    /\ quiet' = q
    /\ offers' = IF q THEN 0 ELSE 1
    /\ net' = IF q THEN net ELSE net \cup {Word("offer", m, id, 0, "none")}

\* The next message, under the endpoint's next id.
Start ==
    /\ sst \in {"Idle", "Done"}
    /\ sm < MsgCount
    /\ Begin(sm + 1, sid + 1, FALSE)
    /\ first' = IF sm = 0 THEN 1 ELSE first
    /\ UNCHANGED <<outcome, receiver>>

\* The endpoint is made again, its message under way lost to it: the next message has the
\* id the former endpoint's first had.
Restart ==
    /\ sst \in Active
    /\ sm < MsgCount
    /\ outcome' = [outcome EXCEPT ![sm] = "abandoned"]
    /\ Begin(sm + 1, 1, QuietRestart)
    /\ first' = sm + 1
    /\ UNCHANGED receiver

\* Every word on a former endpoint's transfer has come or never will: none is on its way, and
\* the receiver holds none back (a lease to count out, a program judging).
FormerHeard ==
    /\ ~\E w \in net : w.m < first
    /\ ~(named # 0 /\ named < first /\ pst \in {"Receiving", "Judging"} \cup Lingering)

QuietOver ==
    /\ quiet
    /\ FormerHeard
    /\ quiet' = FALSE
    /\ offers' = 1
    /\ net' = net \cup {Word("offer", sm, sid, 0, "none")}
    /\ UNCHANGED <<sm, sid, first, sst, sent, asks, outcome, receiver>>

ReOffer ==
    /\ sst = "Offering" /\ ~quiet /\ offers < MaxOffers
    /\ offers' = offers + 1
    /\ net' = net \cup {Word("offer", sm, sid, 0, "none")}
    /\ UNCHANGED <<sm, sid, first, sst, sent, asks, quiet, outcome, receiver>>

GiveUpOffer ==
    /\ sst = "Offering" /\ ~quiet /\ offers = MaxOffers
    /\ sst' = "Done"
    /\ outcome' = [outcome EXCEPT ![sm] = "unanswered"]
    /\ UNCHANGED <<sm, sid, first, sent, offers, asks, quiet, receiver, net>>

SendPiece ==
    /\ sst = "Moving" /\ sent < Pieces
    /\ net' = net \cup {Word("piece", sm, sid, sent, "none")}
    /\ sent' = sent + 1
    /\ UNCHANGED <<sm, sid, first, sst, offers, asks, quiet, outcome, receiver>>

AskEnd ==
    /\ sst = "Moving" /\ sent = Pieces
    /\ sst' = "Asking"
    /\ asks' = 1
    /\ net' = net \cup {Word("end", sm, sid, 0, "none")}
    /\ UNCHANGED <<sm, sid, first, sent, offers, quiet, outcome, receiver>>

ReAsk ==
    /\ sst = "Asking" /\ asks < MaxEnds
    /\ asks' = asks + 1
    /\ net' = net \cup {Word("end", sm, sid, 0, "none")}
    /\ UNCHANGED <<sm, sid, first, sst, sent, offers, quiet, outcome, receiver>>

GiveUpEnd ==
    /\ sst = "Asking" /\ asks = MaxEnds
    /\ sst' = "Done"
    /\ outcome' = [outcome EXCEPT ![sm] = "unconfirmed"]
    /\ UNCHANGED <<sm, sid, first, sent, offers, asks, quiet, receiver, net>>

\* A word the sender takes: of the id it sends under, of what it waits for, and not in its
\* quiet time.
Takes(w) ==
    /\ ~quiet
    /\ w.id = sid
    /\ \/ w.k = "answer" /\ sst = "Offering"
       \/ w.k = "end_answer" /\ sst = "Asking"
       \/ w.k = "abort" /\ sst \in {"Moving", "Asking"}

SenderHears(w) ==
    /\ w.k \notin ToReceiver
    /\ net' = net \ {w}
    /\ IF Takes(w)
       THEN CASE w.k = "answer" ->
                   /\ sst' = "Moving"
                   /\ UNCHANGED <<sm, sid, first, sent, offers, asks, quiet, outcome>>
              [] w.k = "end_answer" ->
                   /\ sst' = "Done"
                   /\ outcome' = [outcome EXCEPT ![sm] =
                                      IF w.r = "accepted" THEN "released" ELSE "notheld"]
                   /\ UNCHANGED <<sm, sid, first, sent, offers, asks, quiet>>
              [] OTHER ->
                   /\ sst' = "Done"
                   /\ outcome' = [outcome EXCEPT ![sm] = "aborted"]
                   /\ UNCHANGED <<sm, sid, first, sent, offers, asks, quiet>>
       ELSE UNCHANGED sender
    /\ UNCHANGED receiver

-----------------------------------------------------------------------------
\* The receiver's place.

\* The place names the transfer of the word w: its id, and not renamed (PlaceSlot::names).
Names(w) == pst # "Free" /\ pid = w.id /\ ~renamed
\* A place renamed by another message holds w's name (renamed_place_of).
RenamedOf(w) == pst # "Free" /\ pid = w.id /\ renamed

Reply(w, k, r) == Word(k, w.m, w.id, 0, r)

Deliver(set) ==
    /\ deliveries' = [y \in Msgs |-> deliveries[y] + (IF y \in set THEN 1 ELSE 0)]
    /\ mixed' = (mixed \/ Cardinality(set) > 1)

\* A transfer is given the place (open, take): it answers taken.
Open(w) ==
    /\ pst' = "Receiving"
    /\ pid' = w.id
    /\ named' = w.m
    /\ arrived' = {} /\ from' = {} /\ again' = FALSE /\ renamed' = FALSE /\ endAsked' = FALSE
    /\ net' = (net \ {w}) \cup {Reply(w, "answer", "accepted")}
    \* a place that remembered a message there remembers it given away (PlaceSlot::former)
    /\ gone' = IF pst = "Returned" THEN named ELSE gone
    /\ UNCHANGED <<deliveries, failed, mixed>>

HearOffer(w) ==
    /\ w.k = "offer"
    /\ CASE Names(w) /\ pst \in {"Receiving", "Judging", "Kept", "Returned"} ->
              \* offered again: answered taken, its first piece starts the message over
              /\ again' = TRUE
              /\ named' = w.m
              /\ net' = (net \ {w}) \cup {Reply(w, "answer", "accepted")}
              /\ UNCHANGED <<gone, pst, pid, arrived, renamed, from, endAsked, deliveries, failed, mixed>>
         [] Names(w) /\ pst = "Failed" ->
              /\ again' = TRUE
              /\ net' = net \ {w}
              /\ UNCHANGED <<gone, pst, pid, named, arrived, renamed, from, endAsked, deliveries,
                             failed, mixed>>
         \* An offer of what failed is late while the place lingers: a sender takes the id up
         \* again only once it has stopped (FormerHeard).
         [] Names(w) /\ pst = "Lost" ->
              /\ net' = net \ {w}
              /\ UNCHANGED receiver
         \* No place names it: a free one, or one that remembers a message there, is taken.
         \* An offer of the message whose place was given to another: sent before its first
         \* piece and late, it opens nothing (offered_late, for a lease after the last word of it
         \* heard, by when no offer of it is on its way).
         [] ~Names(w) /\ w.m = gone ->
              /\ net' = net \ {w}
              /\ UNCHANGED receiver
         [] ~Names(w) /\ w.m # gone /\ (pst = "Free" \/ (pst = "Returned" /\ ~renamed)) -> Open(w)
         [] OTHER ->
              /\ net' = net \ {w}
              /\ UNCHANGED receiver
    /\ UNCHANGED sender

\* The first piece of a transfer offered again starts it over (begin_again); of one that failed
\* it is late, and takes nothing up again.
StartsOver(w) == w.i = 0 /\ Names(w) /\ again /\ pst # "Lost"

HearPiece(w) ==
    /\ w.k = "piece"
    /\ LET over == StartsOver(w)
            retake == over /\ pst = "Returned"
            clear == over /\ pst \in {"Receiving", "Returned"}
            pst1 == IF retake THEN "Receiving" ELSE pst
            ren1 == IF over /\ pst \in {"Kept", "Judging"} THEN TRUE
                    ELSE IF retake THEN FALSE ELSE renamed
            arr0 == IF clear THEN {} ELSE arrived
            from0 == IF clear THEN {} ELSE from
            again1 == IF clear THEN FALSE ELSE again
            joins == pst1 = "Receiving" /\ pid = w.id /\ ~ren1
            arr1 == arr0 \cup {w.i}
            from1 == from0 \cup {w.m}
            whole == arr1 = Idx
        IN  \* an offer heard before the message was whole was of it; one after is another's
            /\ again' = IF joins /\ whole THEN FALSE ELSE again1
            /\ renamed' = ren1
            /\ net' = net \ {w}
            /\ UNCHANGED <<gone, pid, named, failed>>
            /\ IF joins
               THEN /\ arrived' = arr1
                    /\ from' = from1
                    /\ IF whole /\ ~Judges
                       THEN /\ pst' = "Kept" /\ Deliver(from1) /\ UNCHANGED endAsked
                       ELSE IF whole
                            THEN /\ pst' = "Judging" /\ endAsked' = FALSE
                                 /\ UNCHANGED <<deliveries, mixed>>
                            ELSE /\ pst' = "Receiving"
                                 /\ UNCHANGED <<endAsked, deliveries, mixed>>
               ELSE /\ pst' = pst1
                    /\ arrived' = arr0
                    /\ from' = from0
                    /\ UNCHANGED <<endAsked, deliveries, mixed>>
    /\ UNCHANGED sender

HearEnd(w) ==
    /\ w.k = "end"
    /\ CASE Names(w) /\ pst = "Receiving" ->
              \* every piece was sent, and one is missing
              /\ pst' = "Failed"
              /\ failed' = failed \cup {named}
              /\ net' = (net \ {w}) \cup {Reply(w, "end_answer", "notheld")}
              /\ UNCHANGED <<gone, pid, named, arrived, again, renamed, from, endAsked, deliveries, mixed>>
         \* offered again since the message was whole: the end may be another message's under
         \* the id, overtaking its first piece; asked again, a piece has said which by then
         [] Names(w) /\ again /\ pst \in {"Judging", "Kept", "Returned"} ->
              /\ net' = net \ {w}
              /\ UNCHANGED receiver
         [] Names(w) /\ ~again /\ pst = "Judging" ->
              \* answered once the program takes the message
              /\ endAsked' = TRUE
              /\ net' = net \ {w}
              /\ UNCHANGED <<gone, pst, pid, named, arrived, again, renamed, from, deliveries, failed,
                             mixed>>
         [] Names(w) /\ ~again /\ pst \in {"Kept", "Returned"} ->
              /\ net' = (net \ {w}) \cup {Reply(w, "end_answer", "accepted")}
              /\ UNCHANGED receiver
         [] (Names(w) /\ pst \in {"Failed", "Lost"}) \/ RenamedOf(w) ->
              /\ net' = (net \ {w}) \cup {Reply(w, "end_answer", "notheld")}
              /\ UNCHANGED receiver
         \* a transfer this side let go of, or never held: it is done
         [] OTHER ->
              /\ net' = (net \ {w}) \cup {Reply(w, "end_answer", "accepted")}
              /\ UNCHANGED receiver
    /\ UNCHANGED sender

ReceiverHears(w) == HearOffer(w) \/ HearPiece(w) \/ HearEnd(w)

\* A word arrives, or is lost.
Hear(w) == w \in net /\ (SenderHears(w) \/ ReceiverHears(w))

Lose(w) == w \in net /\ net' = net \ {w} /\ UNCHANGED <<sender, receiver>>

\* The lease is over: the transfer was silent for longer than it may.
LeaseOver ==
    /\ pst = "Receiving"
    /\ pst' = "Failed"
    /\ failed' = failed \cup {named}
    /\ net' = net \cup {Word("abort", named, pid, 0, "none")}
    /\ UNCHANGED <<gone, pid, named, arrived, again, renamed, from, endAsked, deliveries, mixed, sender>>

\* The program takes the message it judged: its end, asked meanwhile, is answered.
JudgeKeep ==
    /\ pst = "Judging"
    /\ pst' = "Kept"
    /\ Deliver(from)
    /\ endAsked' = FALSE
    /\ net' = IF endAsked THEN net \cup {Word("end_answer", named, pid, 0, "accepted")} ELSE net
    /\ UNCHANGED <<gone, pid, named, arrived, again, renamed, from, failed, sender>>

\* The program rejects it, or its time to judge is over: given up, its sender told.
JudgeDrop ==
    /\ pst = "Judging"
    /\ pst' = "Failed"
    /\ failed' = failed \cup {named}
    /\ endAsked' = FALSE
    /\ net' = net \cup {Word("abort", named, pid, 0, "none")}
    /\ UNCHANGED <<gone, pid, named, arrived, again, renamed, from, deliveries, mixed, sender>>

GiveBack ==
    /\ pst = "Kept"
    /\ pst' = "Returned"
    /\ UNCHANGED <<gone, pid, named, arrived, again, renamed, from, endAsked, deliveries, failed, mixed,
                   sender, net>>

FailureTold ==
    /\ pst = "Failed"
    /\ pst' = IF RememberLost THEN "Lost" ELSE "Free"
    /\ UNCHANGED <<gone, pid, named, arrived, again, renamed, from, endAsked, deliveries, failed, mixed,
                   sender, net>>

\* No word of the transfer the place names is on its way, and its sender asks no more: the sender
\* of that message, not one made again under its id.
Heard ==
    /\ ~\E w \in net : w.k \in ToReceiver /\ w.id = pid
    /\ ~(sm = named /\ sst \in Active)

LingerOver ==
    /\ pst \in Lingering
    /\ QuietTime => Heard
    /\ pst' = "Free"
    /\ again' = FALSE
    /\ renamed' = FALSE
    /\ UNCHANGED <<gone, pid, named, arrived, from, endAsked, deliveries, failed, mixed, sender, net>>

-----------------------------------------------------------------------------

SenderStep == ReOffer \/ GiveUpOffer \/ SendPiece \/ AskEnd \/ ReAsk \/ GiveUpEnd \/ QuietOver

ReceiverStep == LeaseOver \/ JudgeKeep \/ JudgeDrop \/ GiveBack \/ FailureTold \/ LingerOver

Next ==
    \/ Start \/ Restart \/ SenderStep \/ ReceiverStep
    \/ \E w \in net : Hear(w) \/ Lose(w)

Spec == Init /\ [][Next]_vars

\* Every word is heard or lost in the end, the sender's clocks and the receiver's run out, and the
\* receiving program judges what it is asked to, or its time is over.
LiveSpec ==
    /\ Spec
    /\ WF_vars(SenderStep)
    /\ WF_vars(\E w \in net : Hear(w))
    /\ WF_vars(LeaseOver)
    /\ WF_vars(JudgeKeep \/ JudgeDrop)
    /\ WF_vars(FailureTold)
    /\ WF_vars(LingerOver)

-----------------------------------------------------------------------------
\* What it keeps.

\* No message is handed to the program twice.
AtMostOnce == \A m \in Msgs : deliveries[m] <= 1

\* No message handed over is joined of the pieces of two.
OneMessage == ~mixed

\* A sender told its message is there was told so of a message handed over.
ReleasedIsHeld == \A m \in Msgs : outcome[m] = "released" => deliveries[m] = 1

\* A sender told its message is not there was told so of one never handed over.
NotHeldIsNot == \A m \in Msgs : outcome[m] = "notheld" => deliveries[m] = 0

\* A message whose transfer the receiver failed never ends released.
FailedNotReleased == \A m \in failed : outcome[m] # "released"

\* Every message sent comes to an end.
TransferEnds == \A m \in Msgs : [](sm = m /\ sst \in Active => <>(outcome[m] # "none"))

\* No message is judged for ever.
JudgingEnds == [](pst = "Judging" => <>(pst # "Judging"))

-----------------------------------------------------------------------------
\* Mutants: a step put in place of one of the protocol's by a configuration, to show a check fail
\* that no part taken out fails (README.md).

\* For GiveUpEnd: the sender that gives its end up counts one ask more than it made.
GiveUpEndCountsAsk ==
    /\ sst = "Asking" /\ asks = MaxEnds
    /\ sst' = "Done"
    /\ asks' = asks + 1
    /\ outcome' = [outcome EXCEPT ![sm] = "unconfirmed"]
    /\ UNCHANGED <<sm, sid, first, sent, offers, quiet, receiver, net>>

-----------------------------------------------------------------------------
\* What the protocol implements (SCE ADR 0115, D2).
Service == INSTANCE TransferService WITH
    Msgs <- Msgs,
    delivered <- {m \in Msgs : deliveries[m] > 0},
    outcome <- outcome

Refines == Service!Spec

=============================================================================
