-------------------------- MODULE ReceiverLedger --------------------------
\* The one account a sender keeps of those that receive what it writes, and how they divide their
\* buffers among those that send to them: a link is the account with one receiver, a group the
\* account with several. Written before any code of it: no build holds this protocol yet.
\*
\* A receiver lets each sender write up to a LIMIT, a cumulative number of frames, and what it
\* lets all of them have in its buffer at once never passes the buffer. Of that a FLOOR is each
\* sender's own, which it writes with no word asked; the rest goes to whoever the receiver
\* chooses, any split of it a step of this model. A sender writes only what every receiver it
\* counts has let it. A sender held by a receiver asks again at a beat (AskEvery), saying how far
\* it has written, and a report is said again for it. A receiver that has not taken, within Wait
\* of held time, all that was written when the hold began is LEFT BEHIND: the sender waits for it
\* no more, until the limit it reports covers what was written. What is written past it still
\* comes to its buffer.
\*
\* What is chosen of it, each a constant and none a body of its own:
\*   Wait = 0  a sender waits for nobody and only counts who is behind (the mode "count"); more
\*             than that is the mode "hold". With the mode "none" there is no account at all;
\*   Alone     nobody but the receivers counted hears the sender, as on a link whose peer takes
\*             part: once all of them are behind there is nobody to write to, and it writes
\*             nothing. A group has listeners that say nothing, so it writes on;
\*   Refuse    while a receiver is behind the sender writes to none, until it is back or its lease
\*             ends; otherwise the others are written to and it is not waited for.
\*
\* What it keeps:
\*   Fits              what a receiver lets its senders have in its buffer is within the buffer;
\*   LossOnlyBehind    a frame is lost at a receiver's buffer only once a sender went on without
\*                     it;
\*   LostWithinPast    no more frames are lost at a receiver than were written past it, all its
\*                     senders together. Fewer may be, for those that fit its buffer are taken;
\*                     and of one sender more may be, whose frame found the buffer full of
\*                     another's (the configuration "past_of_each");
\*   LosesNothing      no frame is lost at any buffer. It is kept where a sender never goes on
\*                     without a receiver (Alone with one, or Refuse), and where every reader is
\*                     late by less than the wait, however fast the senders. Where a reader is
\*                     later than the wait it takes a buffer of Pace * Late + Lane: what comes
\*                     while it is late, and what had waited at the sender, which comes at once
\*                     when it goes on. A sender that never waits needs the first alone (the
\*                     configurations "in_time" and "later");
\*   HealthyKept       a receiver whose reader is never late by more than Late is left behind by
\*                     none. (Losses + 1) * Late + Losses * AskEvery < Wait is enough for it: each
\*                     control datagram lost costs the next ask and the reader's lateness once
\*                     more. With none lost it is Late < Wait. At equality it fails (the two
\*                     "at_the_wait" configurations);
\*   NotCrossed        with nothing lost and nothing unread, no two senders each wait for the
\*                     receiver that let the other go on;
\*   StandsOnce        a receiver holds a sender at most Wait until it has taken what was written
\*                     when the hold began, however little at a time it takes;
\*   AllWritten        under fairness, every sender writes all its frames, a receiver that reads
\*                     no more beside it or not. Not kept with Alone or Refuse;
\*   WrittenOnceRead   under fairness, and where each receiver reads again or dies, every sender
\*                     writes all its frames or has nobody left;
\*   Back              under fairness, a receiver that reads again is counted again.
\* Each constant that is a part of the protocol can be switched off, and TLC must then find a
\* violation.
\*
\* Taken as given:
\*   A healthy reader that wakes reads until its socket is empty. Late runs from a datagram's
\*     leaving its sender to the report of its taking standing at that sender: the reader's own
\*     lateness and both flights.
\*   The datagrams of one sender reach a receiver in order. Of the control datagrams (an ask, a
\*     report) at most Losses are lost, none on a stream; a frame is lost at a full buffer alone,
\*     so a frame lost on the wire, which is known by the next number or the next ask as one lost
\*     here is, is not a step.
\*   Room for the control datagrams is kept apart from the buffer divided here.
\*   Every node modelled takes part. One that says no limit is not counted by a sender, and one
\*     that sends with no limit asked can fill a receiver's buffer: neither is protected by this
\*     protocol.
\*   A receiver's lease ends some time after it died and at no other: how long is the session's.
\*
\* Neither upstream has a limit of this kind: a sender of zenoh or zenoh-pico learns nothing of
\* what its receivers have taken.
EXTENDS Integers, FiniteSets

CONSTANTS
    Senders, Receivers,
    Sick,           \* the receivers that read as they like, or not at all, until they recover
    Dies,           \* those of them that may die
    Frames,         \* the frames each sender writes (bounds the exploration)
    Buffer,         \* the frames a receiver's socket holds
    Floor,          \* the frames that are each sender's own at each receiver
    Wait,           \* the held time after which a receiver is left behind
    Late,           \* the most a healthy reader is late
    AskEvery,       \* the held time between two asks
    Losses,         \* the control datagrams that may be lost (bounds the exploration)
    Divide,         \* a receiver's limits together stay within its buffer
    KeepFloor,      \* each sender keeps a floor of its own at each receiver
    Retell,         \* a sender held, or that left a receiver behind, asks again
    LeaveBehind,    \* a receiver that used up the wait is counted no more
    MarkStands,     \* the wait starts again when what was written at its start is taken, not
                    \* whenever anything is
    LeaseEnds,      \* the row of a receiver that died ends with its lease
    LeaseOnly,      \* and with nothing else: one left behind keeps its row
    Pace,           \* the frames each sender comes to have to write in a tick, and writes at once
                    \* where nothing holds it; 0 for all from the start, written when it likes
    Lane,           \* the frames that may wait at a sender whose pace is set: past them its program
                    \* offers none
    Alone,          \* nobody but the receivers counted hears the senders
    Refuse          \* a sender writes to none while one is behind

VARIABLES
    sent,     \* sent[s]: the frames s has written
    queue,    \* queue[m][s]: the frames of s in m's buffer, by number
    known,    \* known[m][s]: how far m has heard that s has written
    limit,    \* limit[m][s]: how far m has let s write
    asked,    \* asked[m][s]: what an unread ask of s at m says it has written, or -1
    late,     \* late[m]: how long m's reader has left something unread
    well,     \* well[m]: m's reader is healthy
    heard,    \* heard[s][m]: the limit of m that reached s
    behind,   \* behind[s]: the receivers s does not wait for
    dead,     \* the receivers that died
    ended,    \* ended[s]: the receivers whose row at s ended
    offered,  \* offered[s]: the frames s has come to have to write
    mark,     \* mark[s][m]: what s had written when m began to hold it, or 0
    clock,    \* clock[s][m]: the held time counted against m
    beat,     \* beat[s]: the time since s last asked
    losses,   \* the control datagrams lost
    stood,    \* history: the held time since m took all that was written when the hold began
    ever,     \* history: the receivers some sender left behind
    past,     \* history: past[m][s]: the frames s wrote while it did not wait for m
    lost      \* history: lost[m][s]: the frames of s lost at m's buffer

vars == <<sent, queue, known, limit, asked, late, well, heard, behind, dead, ended, mark, clock,
          beat, losses, stood, ever, past, lost, offered>>

Numbers == 0..Frames

RECURSIVE Sum(_, _)
Sum(f, S) == IF S = {} THEN 0 ELSE LET x == CHOOSE y \in S : TRUE IN f[x] + Sum(f, S \ {x})

Max(a, b) == IF a >= b THEN a ELSE b
Min(a, b) == IF a <= b THEN a ELSE b
Least(S) == CHOOSE x \in S : \A y \in S : x <= y

InBuffer(m) == Sum([s \in Senders |-> Cardinality(queue[m][s])], Senders)

\* What m has taken of a sender: all before the oldest frame it has unread, and all it has heard
\* of where it has none. A frame lost is passed over so.
TakenOf(q, k) == IF q = {} THEN k ELSE Least(q) - 1

Unread(m) == \/ \E s \in Senders : queue[m][s] # {}
             \/ \E s \in Senders : asked[m][s] >= 0

Holds(m, s) == /\ m \notin behind[s] \cup ended[s]
               /\ sent[s] < offered[s]
               /\ heard[s][m] <= sent[s]

\* Whether s may write its next frame: every receiver it counts has let it, and there is one, or
\* listeners it does not count.
Goes(s) == /\ \A m \in Receivers : ~Holds(m, s)
           /\ Refuse => behind[s] = {}
           /\ Alone => Receivers # behind[s] \cup ended[s]

NeedsAWord(s) == behind[s] # {} \/ \E m \in Receivers : Holds(m, s)

\* The limits a receiver may say next, having taken so much of each sender: none lower than before.
\* With no floor kept the receiver still lets out all it has, so that what fails is the floor.
Limits(was, taken) ==
    {f \in [Senders -> Numbers] :
        /\ \A s \in Senders : f[s] >= was[s]
        /\ KeepFloor => \A s \in Senders : f[s] >= Min(Frames, taken[s] + Floor)
        /\ IF Divide
           THEN LET room == [s \in Senders |-> Max(0, f[s] - taken[s])]
                IN /\ Sum(room, Senders) <= Buffer
                   /\ ~KeepFloor => \/ Sum(room, Senders) = Buffer
                                    \/ \A s \in Senders : f[s] = Frames
           ELSE \A s \in Senders : f[s] = Min(Frames, taken[s] + Buffer)}

None == [s \in Senders |-> 0]

Init ==
    /\ sent = [s \in Senders |-> 0]
    /\ queue = [m \in Receivers |-> [s \in Senders |-> {}]]
    /\ known = [m \in Receivers |-> None]
    /\ limit \in [Receivers -> Limits(None, None)]
    /\ asked = [m \in Receivers |-> [s \in Senders |-> -1]]
    /\ late = [m \in Receivers |-> 0]
    /\ well = [m \in Receivers |-> m \notin Sick]
    /\ heard = [s \in Senders |-> [m \in Receivers |-> limit[m][s]]]
    /\ behind = [s \in Senders |-> {}]
    /\ dead = {}
    /\ ended = [s \in Senders |-> {}]
    /\ mark = [s \in Senders |-> [m \in Receivers |-> 0]]
    /\ clock = [s \in Senders |-> [m \in Receivers |-> 0]]
    /\ beat = [s \in Senders |-> 0]
    /\ losses = 0
    /\ stood = [s \in Senders |-> [m \in Receivers |-> 0]]
    /\ ever = {}
    /\ past = [m \in Receivers |-> None]
    /\ lost = [m \in Receivers |-> None]
    /\ offered = [s \in Senders |-> IF Pace = 0 THEN Frames ELSE Min(Frames, Pace)]

\* A sender held by none writes its next frame, which reaches every receiver that lives.
Send(s) ==
    /\ sent[s] < offered[s]
    /\ Goes(s)
    /\ LET n == sent[s] + 1
           full == {m \in Receivers \ dead : InBuffer(m) >= Buffer}
       IN /\ sent' = [sent EXCEPT ![s] = n]
          /\ queue' = [m \in Receivers |-> IF m \in full \cup dead THEN queue[m]
                                         ELSE [queue[m] EXCEPT ![s] = @ \cup {n}]]
          /\ known' = [m \in Receivers |-> IF m \in full \cup dead THEN known[m]
                                         ELSE [known[m] EXCEPT ![s] = n]]
          /\ lost' = [m \in Receivers |-> IF m \in full THEN [lost[m] EXCEPT ![s] = @ + 1]
                                       ELSE lost[m]]
          /\ past' = [m \in Receivers |-> IF m \in behind[s] THEN [past[m] EXCEPT ![s] = @ + 1]
                                       ELSE past[m]]
    /\ UNCHANGED <<limit, asked, late, well, heard, behind, dead, ended, mark, clock, beat,
                   losses, stood, ever, offered>>

\* m has these frames left unread and has heard so far of each sender: it says its new limits. The
\* report reaches every sender, or, one datagram of the losses spent, some of them only.
Report(m, left, heardOf) ==
    LET taken == [s \in Senders |-> TakenOf(left[s], heardOf[s])]
        was == [s \in Senders |-> TakenOf(queue[m][s], known[m][s])]
    IN \E f \in Limits(limit[m], taken), reached \in SUBSET Senders :
        /\ reached # Senders => losses < Losses
        /\ losses' = IF reached = Senders THEN losses ELSE losses + 1
        /\ limit' = [limit EXCEPT ![m] = f]
        /\ heard' = [s \in Senders |->
                        IF s \in reached THEN [heard[s] EXCEPT ![m] = Max(@, f[s])] ELSE heard[s]]
        /\ behind' = [s \in Senders |->
                        IF s \in reached /\ f[s] >= sent[s] THEN behind[s] \ {m} ELSE behind[s]]
        /\ LET over(s) == s \in reached /\ taken[s] >= mark[s][m]
               again(s) == \/ over(s)
                           \/ ~MarkStands /\ s \in reached /\ taken[s] > was[s]
           IN /\ mark' = [s \in Senders |-> IF over(s) THEN [mark[s] EXCEPT ![m] = 0] ELSE mark[s]]
              /\ clock' = [s \in Senders |->
                              IF again(s) THEN [clock[s] EXCEPT ![m] = 0] ELSE clock[s]]
              /\ stood' = [s \in Senders |->
                              IF over(s) THEN [stood[s] EXCEPT ![m] = 0] ELSE stood[s]]

\* m's reader wakes and reads until nothing is left, the asks too, then reports.
Turn(m) ==
    /\ Unread(m) /\ m \notin dead
    /\ LET hears == [s \in Senders |-> Max(known[m][s], asked[m][s])]
           empty == [s \in Senders |-> {}]
       IN /\ queue' = [queue EXCEPT ![m] = empty]
          /\ known' = [known EXCEPT ![m] = hears]
          /\ Report(m, empty, hears)
    /\ asked' = [asked EXCEPT ![m] = [s \in Senders |-> -1]]
    /\ late' = [late EXCEPT ![m] = 0]
    /\ UNCHANGED <<sent, well, dead, ended, beat, ever, past, lost, offered>>

\* A reader that is not well takes one frame.
Drip(m, s) ==
    /\ ~well[m] /\ m \notin dead /\ queue[m][s] # {}
    /\ LET left == [queue[m] EXCEPT ![s] = @ \ {Least(@)}]
       IN /\ queue' = [queue EXCEPT ![m] = left]
          /\ Report(m, left, known[m])
    /\ UNCHANGED <<sent, known, asked, late, well, dead, ended, beat, ever, past, lost, offered>>

Recover(m) ==
    /\ ~well[m] /\ m \notin dead
    /\ well' = [well EXCEPT ![m] = TRUE]
    /\ UNCHANGED <<sent, queue, known, limit, asked, late, heard, behind, dead, ended, mark,
                   clock, beat, losses, stood, ever, past, lost, offered>>

Die(m) ==
    /\ m \in Dies \ dead /\ ~well[m]
    /\ dead' = dead \cup {m}
    /\ UNCHANGED <<sent, queue, known, limit, asked, late, well, heard, behind, ended, mark,
                   clock, beat, losses, stood, ever, past, lost, offered>>

\* The lease of a receiver that died ends its row at s.
Expire(s, m) ==
    /\ LeaseEnds /\ m \in dead \ ended[s]
    /\ ended' = [ended EXCEPT ![s] = @ \cup {m}]
    /\ behind' = [behind EXCEPT ![s] = @ \ {m}]
    /\ mark' = [mark EXCEPT ![s][m] = 0]
    /\ clock' = [clock EXCEPT ![s][m] = 0]
    /\ stood' = [stood EXCEPT ![s][m] = 0]
    /\ UNCHANGED <<sent, queue, known, limit, asked, late, well, heard, dead, beat, losses, ever,
                   past, lost, offered>>

\* A sender held, or that left a receiver behind, says how far it has written.
Ask(s) ==
    /\ Retell /\ NeedsAWord(s) /\ beat[s] >= AskEvery
    /\ \E reached \in SUBSET Receivers :
        /\ reached # Receivers => losses < Losses
        /\ losses' = IF reached = Receivers THEN losses ELSE losses + 1
        /\ asked' = [m \in Receivers |-> IF m \in reached THEN [asked[m] EXCEPT ![s] = sent[s]]
                                       ELSE asked[m]]
    /\ beat' = [beat EXCEPT ![s] = 0]
    /\ UNCHANGED <<sent, queue, known, limit, late, well, heard, behind, dead, ended, mark,
                   clock, stood, ever, past, lost, offered>>

UsedUp(s, m) == Holds(m, s) /\ clock[s][m] >= Wait

\* A receiver that used up the wait is waited for no more, its row kept.
Leave(s, m) ==
    /\ LeaveBehind /\ UsedUp(s, m)
    /\ behind' = IF LeaseOnly THEN [behind EXCEPT ![s] = @ \cup {m}] ELSE behind
    /\ ended' = IF LeaseOnly THEN ended ELSE [ended EXCEPT ![s] = @ \cup {m}]
    /\ mark' = [mark EXCEPT ![s][m] = 0]
    /\ clock' = [clock EXCEPT ![s][m] = 0]
    /\ stood' = [stood EXCEPT ![s][m] = 0]
    /\ ever' = ever \cup {m}
    /\ UNCHANGED <<sent, queue, known, limit, asked, late, well, heard, dead, beat, losses, past,
                   lost, offered>>

\* Time passes only where nothing that is due stands: a healthy reader's turn, an ask, a receiver
\* left behind.
Tick ==
    /\ \A m \in Receivers : well[m] /\ Unread(m) => late[m] < Late
    /\ \A s \in Senders, m \in Receivers : LeaveBehind => ~UsedUp(s, m)
    /\ \A s \in Senders : Retell /\ NeedsAWord(s) => beat[s] < AskEvery
    /\ Pace > 0 => \A s \in Senders : ~(sent[s] < offered[s] /\ Goes(s))
    /\ late' = [m \in Receivers |-> IF well[m] /\ Unread(m) THEN late[m] + 1 ELSE 0]
    /\ clock' = [s \in Senders |-> [m \in Receivers |->
                    IF Holds(m, s) THEN Min(Wait, clock[s][m] + 1) ELSE clock[s][m]]]
    /\ stood' = [s \in Senders |-> [m \in Receivers |->
                    IF Holds(m, s) THEN Min(Wait + 1, stood[s][m] + 1) ELSE stood[s][m]]]
    /\ mark' = [s \in Senders |-> [m \in Receivers |->
                    IF Holds(m, s) /\ mark[s][m] = 0 THEN sent[s] ELSE mark[s][m]]]
    /\ beat' = [s \in Senders |-> IF Retell /\ NeedsAWord(s) THEN beat[s] + 1 ELSE 0]
    /\ offered' = [s \in Senders |->
                    Max(offered[s], Least({Frames, offered[s] + Pace, sent[s] + Lane}))]
    /\ UNCHANGED <<sent, queue, known, limit, asked, well, heard, behind, dead, ended, losses,
                   ever, past, lost>>

Next ==
    \/ \E s \in Senders : \/ Send(s) \/ Ask(s)
                         \/ \E m \in Receivers : Leave(s, m) \/ Expire(s, m) \/ Drip(m, s)
    \/ \E m \in Receivers : Turn(m) \/ Recover(m) \/ Die(m)
    \/ Tick

Spec == Init /\ [][Next]_vars

LiveSpec ==
    /\ Spec
    /\ WF_vars(Tick)
    /\ \A s \in Senders : WF_vars(Send(s)) /\ WF_vars(Ask(s))
    /\ \A s \in Senders, m \in Receivers : WF_vars(Leave(s, m)) /\ WF_vars(Expire(s, m))
    /\ \A m \in Receivers : WF_vars(well[m] /\ Turn(m))

-----------------------------------------------------------------------------
\* The limits a receiver has said, less what it has taken, are within its buffer.
Fits == \A m \in Receivers :
    Sum([s \in Senders |-> Max(0, limit[m][s] - TakenOf(queue[m][s], known[m][s]))], Senders)
        <= Buffer

LossOnlyBehind == \A m \in Receivers : lost[m] # None => m \in ever

LostWithinPast == \A m \in Receivers : Sum(lost[m], Senders) <= Sum(past[m], Senders)

LostWithinPastOfEach == \A m \in Receivers, s \in Senders : lost[m][s] <= past[m][s]

LosesNothing == \A m \in Receivers : lost[m] = None

HealthyKept == ever \subseteq Sick

\* Where nothing is unread, no two senders are each held by the receiver that let the other go on.
NotCrossed == (\A m \in Receivers : ~Unread(m)) =>
    \A s, t \in Senders, m, n \in Receivers :
        ~(Holds(m, s) /\ ~Holds(n, s) /\ Holds(n, t) /\ ~Holds(m, t))

StandsOnce == \A s \in Senders, m \in Receivers : stood[s][m] <= Wait

AllWritten == \A s \in Senders : <>(sent[s] = Frames)

WrittenOnceRead ==
    (\A m \in Receivers : <>(well[m] \/ m \in dead)) =>
        \A s \in Senders : <>(sent[s] = Frames \/ (Alone /\ ended[s] = Receivers))

Back == \A s \in Senders, m \in Receivers :
    (m \in behind[s] \cup ended[s] /\ well[m]) ~> (m \notin behind[s] \cup ended[s])
=============================================================================
