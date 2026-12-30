---------------------------- MODULE GroupCredit ----------------------------
\* How the nodes that send to one group divide the receive buffer of each member, and how a member
\* that does not keep up holds the others no longer than a bound. Written before any code of it: no
\* build holds this protocol yet.
\*
\* A member lets each sender write up to a LIMIT, a cumulative number of frames, and what it lets
\* all of them have in its buffer at once never passes the buffer. Of that a FLOOR is each sender's
\* own, which it writes with no word asked; the rest goes to whoever the member chooses, any split of
\* it a step of this model. A sender writes only what every member it counts has let it. A sender held by a
\* member asks again at a beat (AskEvery), saying how far it has written, and a report is said again for
\* it. A member that has not taken, within Wait of held time, all that was written when the hold began
\* is LEFT BEHIND: the sender counts it no more, until the limit it reports covers what was written.
\*
\* What it keeps:
\*   Fits             what a member lets its senders have in its buffer is within the buffer;
\*   LossOnlyBehind   a frame is lost at a member's buffer only once a sender went on without it;
\*   HealthyKept      a member whose reader is never late by more than Late is left behind by none.
\*                    (Losses + 1) * Late + Losses * AskEvery < Wait is enough for it: each control
\*                    datagram lost costs the next ask and the reader's lateness once more. With none
\*                    lost it is Late < Wait. At equality it fails (the two "at_the_wait"
\*                    configurations);
\*   NotCrossed       with nothing lost and nothing unread, no two senders each wait for the member that let
\*                    the other go on;
\*   StandsOnce       a member holds a sender at most Wait until it has taken what was written when
\*                    the hold began, however little at a time it takes;
\*   AllWritten       under fairness, every sender writes all its frames, a member that reads no more
\*                    beside it or not;
\*   Back             under fairness, a member that reads again is counted again.
\* Each constant that is a part of the protocol can be switched off, and TLC must then find a
\* violation.
\*
\* Taken as given:
\*   A healthy reader that wakes reads until its socket is empty. Late runs from a datagram's
\*     leaving its sender to the report of its taking standing at that sender: the reader's own
\*     lateness and both flights.
\*   The datagrams of one sender reach a member in order. Of the control datagrams (an ask, a
\*     report) at most Losses are lost; a frame is lost at a full buffer alone, so a frame lost on
\*     the wire, which is known by the next number or the next ask as one lost here is, is not a step.
\*   Room for the control datagrams is kept apart from the buffer divided here.
\*   Every node modelled takes part. One that says no limit is not counted by a sender, and one that
\*     sends with no limit asked can fill a member's buffer: neither is protected by this protocol.
\*
\* Neither upstream has a limit of this kind: a sender of zenoh or zenoh-pico learns nothing of what
\* a member of its group has taken.
EXTENDS Integers, FiniteSets

CONSTANTS
    Senders, Members,
    Sick,           \* the members that read as they like, or not at all, until they recover
    Frames,         \* the frames each sender writes (bounds the exploration)
    Buffer,         \* the frames a member's socket holds
    Floor,          \* the frames that are each sender's own at each member
    Wait,           \* the held time after which a member is left behind
    Late,           \* the most a healthy reader is late
    AskEvery,       \* the held time between two asks
    Losses,         \* the control datagrams that may be lost (bounds the exploration)
    Divide,         \* a member's limits together stay within its buffer
    KeepFloor,      \* each sender keeps a floor of its own at each member
    Retell,         \* a sender held, or that left a member behind, asks again
    LeaveBehind,    \* a member that used up the wait is counted no more
    MarkStands      \* the wait starts again when what was written at its start is taken, not
                    \* whenever anything is

VARIABLES
    sent,     \* sent[s]: the frames s has written
    queue,    \* queue[m][s]: the frames of s in m's buffer, by number
    known,    \* known[m][s]: how far m has heard that s has written
    limit,    \* limit[m][s]: how far m has let s write
    asked,    \* asked[m][s]: what an unread ask of s at m says it has written, or -1
    late,     \* late[m]: how long m's reader has left something unread
    well,     \* well[m]: m's reader is healthy
    heard,    \* heard[s][m]: the limit of m that reached s
    behind,   \* behind[s]: the members s counts no more
    mark,     \* mark[s][m]: what s had written when m began to hold it, or 0
    clock,    \* clock[s][m]: the held time counted against m
    beat,     \* beat[s]: the time since s last asked
    losses,   \* the control datagrams lost
    stood,    \* history: the held time since m took all that was written when the hold began
    ever,     \* history: the members some sender left behind
    lostAt    \* history: the members at whose buffer a frame was lost

vars == <<sent, queue, known, limit, asked, late, well, heard, behind, mark, clock, beat, losses,
          stood, ever, lostAt>>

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

Holds(m, s) == /\ m \notin behind[s]
               /\ sent[s] < Frames
               /\ heard[s][m] <= sent[s]

NeedsAWord(s) == behind[s] # {} \/ \E m \in Members : Holds(m, s)

\* The limits a member may say next, having taken so much of each sender: none lower than before.
\* With no floor kept the member still lets out all it has, so that what fails is the floor.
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
    /\ queue = [m \in Members |-> [s \in Senders |-> {}]]
    /\ known = [m \in Members |-> None]
    /\ limit \in [Members -> Limits(None, None)]
    /\ asked = [m \in Members |-> [s \in Senders |-> -1]]
    /\ late = [m \in Members |-> 0]
    /\ well = [m \in Members |-> m \notin Sick]
    /\ heard = [s \in Senders |-> [m \in Members |-> limit[m][s]]]
    /\ behind = [s \in Senders |-> {}]
    /\ mark = [s \in Senders |-> [m \in Members |-> 0]]
    /\ clock = [s \in Senders |-> [m \in Members |-> 0]]
    /\ beat = [s \in Senders |-> 0]
    /\ losses = 0
    /\ stood = [s \in Senders |-> [m \in Members |-> 0]]
    /\ ever = {}
    /\ lostAt = {}

\* A sender that no member it counts holds writes its next frame to the group.
Send(s) ==
    /\ sent[s] < Frames
    /\ \A m \in Members : ~Holds(m, s)
    /\ LET n == sent[s] + 1
           full == {m \in Members : InBuffer(m) >= Buffer}
       IN /\ sent' = [sent EXCEPT ![s] = n]
          /\ queue' = [m \in Members |-> IF m \in full THEN queue[m]
                                         ELSE [queue[m] EXCEPT ![s] = @ \cup {n}]]
          /\ known' = [m \in Members |-> IF m \in full THEN known[m]
                                         ELSE [known[m] EXCEPT ![s] = n]]
          /\ lostAt' = lostAt \cup full
    /\ UNCHANGED <<limit, asked, late, well, heard, behind, mark, clock, beat, losses, stood, ever>>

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
              /\ clock' = [s \in Senders |-> IF again(s) THEN [clock[s] EXCEPT ![m] = 0] ELSE clock[s]]
              /\ stood' = [s \in Senders |-> IF over(s) THEN [stood[s] EXCEPT ![m] = 0] ELSE stood[s]]

\* m's reader wakes and reads until nothing is left, the asks too, then reports.
Turn(m) ==
    /\ Unread(m)
    /\ LET hears == [s \in Senders |-> Max(known[m][s], asked[m][s])]
           empty == [s \in Senders |-> {}]
       IN /\ queue' = [queue EXCEPT ![m] = empty]
          /\ known' = [known EXCEPT ![m] = hears]
          /\ Report(m, empty, hears)
    /\ asked' = [asked EXCEPT ![m] = [s \in Senders |-> -1]]
    /\ late' = [late EXCEPT ![m] = 0]
    /\ UNCHANGED <<sent, well, beat, ever, lostAt>>

\* A reader that is not well takes one frame.
Drip(m, s) ==
    /\ ~well[m] /\ queue[m][s] # {}
    /\ LET left == [queue[m] EXCEPT ![s] = @ \ {Least(@)}]
       IN /\ queue' = [queue EXCEPT ![m] = left]
          /\ Report(m, left, known[m])
    /\ UNCHANGED <<sent, known, asked, late, well, beat, ever, lostAt>>

Recover(m) ==
    /\ ~well[m]
    /\ well' = [well EXCEPT ![m] = TRUE]
    /\ UNCHANGED <<sent, queue, known, limit, asked, late, heard, behind, mark, clock, beat, losses,
                   stood, ever, lostAt>>

\* A sender held, or that left a member behind, says to the group how far it has written.
Ask(s) ==
    /\ Retell /\ NeedsAWord(s) /\ beat[s] >= AskEvery
    /\ \E reached \in SUBSET Members :
        /\ reached # Members => losses < Losses
        /\ losses' = IF reached = Members THEN losses ELSE losses + 1
        /\ asked' = [m \in Members |-> IF m \in reached THEN [asked[m] EXCEPT ![s] = sent[s]]
                                       ELSE asked[m]]
    /\ beat' = [beat EXCEPT ![s] = 0]
    /\ UNCHANGED <<sent, queue, known, limit, late, well, heard, behind, mark, clock, stood, ever, lostAt>>

UsedUp(s, m) == Holds(m, s) /\ clock[s][m] >= Wait

\* A member that used up the wait is counted no more: the frame goes to the others.
Leave(s, m) ==
    /\ LeaveBehind /\ UsedUp(s, m)
    /\ behind' = [behind EXCEPT ![s] = @ \cup {m}]
    /\ mark' = [mark EXCEPT ![s][m] = 0]
    /\ clock' = [clock EXCEPT ![s][m] = 0]
    /\ stood' = [stood EXCEPT ![s][m] = 0]
    /\ ever' = ever \cup {m}
    /\ UNCHANGED <<sent, queue, known, limit, asked, late, well, heard, beat, losses, lostAt>>

\* Time passes only where nothing that is due stands: a healthy reader's turn, an ask, a member's end.
Tick ==
    /\ \A m \in Members : well[m] /\ Unread(m) => late[m] < Late
    /\ \A s \in Senders, m \in Members : LeaveBehind => ~UsedUp(s, m)
    /\ \A s \in Senders : Retell /\ NeedsAWord(s) => beat[s] < AskEvery
    /\ late' = [m \in Members |-> IF well[m] /\ Unread(m) THEN late[m] + 1 ELSE 0]
    /\ clock' = [s \in Senders |-> [m \in Members |->
                    IF Holds(m, s) THEN Min(Wait, clock[s][m] + 1) ELSE clock[s][m]]]
    /\ stood' = [s \in Senders |-> [m \in Members |->
                    IF Holds(m, s) THEN Min(Wait + 1, stood[s][m] + 1) ELSE stood[s][m]]]
    /\ mark' = [s \in Senders |-> [m \in Members |->
                    IF Holds(m, s) /\ mark[s][m] = 0 THEN sent[s] ELSE mark[s][m]]]
    /\ beat' = [s \in Senders |-> IF Retell /\ NeedsAWord(s) THEN beat[s] + 1 ELSE 0]
    /\ UNCHANGED <<sent, queue, known, limit, asked, well, heard, behind, losses, ever, lostAt>>

Next ==
    \/ \E s \in Senders : Send(s) \/ Ask(s) \/ \E m \in Members : Leave(s, m) \/ Drip(m, s)
    \/ \E m \in Members : Turn(m) \/ Recover(m)
    \/ Tick

Spec == Init /\ [][Next]_vars

LiveSpec ==
    /\ Spec
    /\ WF_vars(Tick)
    /\ \A s \in Senders : WF_vars(Send(s)) /\ WF_vars(Ask(s))
    /\ \A s \in Senders, m \in Members : WF_vars(Leave(s, m))
    /\ \A m \in Members : WF_vars(well[m] /\ Turn(m))

-----------------------------------------------------------------------------
\* The limits a member has said, less what it has taken, are within its buffer.
Fits == \A m \in Members :
    Sum([s \in Senders |-> Max(0, limit[m][s] - TakenOf(queue[m][s], known[m][s]))], Senders) <= Buffer

LossOnlyBehind == lostAt \subseteq ever

HealthyKept == ever \subseteq Sick

\* Where nothing is unread, no two senders are each held by the member that let the other go on.
NotCrossed == (\A m \in Members : ~Unread(m)) =>
    \A s, t \in Senders, m, n \in Members :
        ~(Holds(m, s) /\ ~Holds(n, s) /\ Holds(n, t) /\ ~Holds(m, t))

StandsOnce == \A s \in Senders, m \in Members : stood[s][m] <= Wait

AllWritten == \A s \in Senders : <>(sent[s] = Frames)

Back == \A s \in Senders, m \in Members : (m \in behind[s] /\ well[m]) ~> (m \notin behind[s])
=============================================================================
