---------------------------- MODULE FrameNumbers ----------------------------
\* When a frame takes its sequence number: as the writer of its link takes its record up to write it,
\* and not as its sender lays it out. What a sender lays is a record with a gap where the number
\* goes. Records wait for their link in order, may be given up while they wait, and are lost with a
\* link that ends. An aggregate has several links; a channel (a conduit's reliable or best effort
\* half) is written on one of them, and moves to another once that one ended. Each channel has one
\* count, whichever link writes it.
\*
\* The methods are known ones: a number is taken by what leaves and not by what is asked to, as a
\* sender of PR-SCTP that abandons a message before it has a number has no word to say to its peer
\* (RFC 3758); and one writer at a time takes the records of a lane in order.
\*
\* What it keeps:
\*   NoHole     on one link, the number of each frame of a channel is the one after the frame before
\*              it, or one more where the record asks for a number to be left out (the frame behind a
\*              chain that ended with no stop): whatever was given up, the peer sees no gap that is
\*              not meant. A peer drops what it staged of a chain at a gap;
\*   Rises      a channel's numbers rise, over all its links: none is used twice;
\*   InOrder    a channel's frames leave in the order they were laid;
\*   SaysLast   a frame that takes no number and repeats the last one (a KeepAlive said as an empty
\*              frame) repeats the number of the frame that left last. Such a frame is said on a
\*              link that is its session's one link alone (SayOnMany): a peer told a number it was
\*              not sent yet would pass over the frame that takes it, and a link that ended may give
\*              back a number another link already said;
\*   Fits       the number fits the gap its sender left. The gap is judged when the record is laid,
\*              since what it takes is counted in the length of the frame.
\* Each constant that is a part of the protocol can be switched off, and TLC must then find a
\* violation.
\*
\* Taken as given:
\*   A link's writer is one at a time (its lane's word), and so are the senders of a channel (the
\*     conduit's hold): neither is a step here.
\*   A record of which a byte was taken is written to its end or lost with its link, so it is a
\*     frame that left.
\*   A link that ends may lose what it had written: the peer of an aggregate can see a gap then,
\*     with any numbering. NoHole is of one link for that.
\*   The numbers a gap is judged over are fewer than those of the widest width of the ring, which
\*     Ring and Narrow are chosen to keep: the smallest ring of two widths has 128 numbers of one
\*     byte and 16,256 of two, and a link holds a few tens of records.
EXTENDS Integers, Sequences, FiniteSets

CONSTANTS
    Chans, Links,
    Frames,         \* how many records are laid in all
    Queue,          \* how many a link holds, the one in its writer's hand beside them
    Ring,           \* the numbers run from 0 to Ring - 1
    Narrow,         \* a number under it is one byte long, and any other two
    AtWrite,        \* the number is taken as the record is taken up; else as it is laid
    GiveBack,       \* a frame of which nothing was taken gives its number back when it is dropped
    LastOnly,       \* and only while it is the last its channel took, one comparison with the count
    SaidByWriter,   \* the repeated number is read by the writer; else by the sender
    GapCountsWait,  \* the gap is judged over what waits before the record
    GapCountsHand,  \* and over a record in a writer's hand, on any link, whose number may come back
    SayOnMany       \* a KeepAlive is said as such a frame where the session has several links too

None == [kind |-> "none"]

VARIABLES
    q,      \* the records that wait, a sequence a link
    hand,   \* the record in each writer's hand, numbered, no byte of it taken yet
    up,     \* the links that stand
    home,   \* the link each channel is written on
    count,  \* the number each channel's next frame takes, not wrapped
    left,   \* what left, a sequence a channel
    laid,   \* how many records were laid
    fits    \* whether every number written so far fit its gap

vars == <<q, hand, up, home, count, left, laid, fits>>

Width(n) == IF n % Ring < Narrow THEN 1 ELSE 2
Max(a, b) == IF a > b THEN a ELSE b

RECURSIVE Spends(_, _)
\* How many numbers the records of x in s take.
Spends(s, x) ==
    IF s = <<>> THEN 0
    ELSE Spends(Tail(s), x)
         + (IF Head(s).chan = x /\ Head(s).kind = "frame" THEN 1 + Head(s).skip ELSE 0)

InHand(m, x) == hand[m].kind = "frame" /\ hand[m].chan = x

\* The gap of a record of x laid on m that spends own numbers: the widest of the count, of what it
\* is once a record in a hand gives its number back, and of the last the record can take.
GapOf(m, x, own) ==
    LET high == IF GapCountsWait THEN count[x] + Spends(q[m], x) + own - 1 ELSE count[x]
        back == \E k0 \in Links : InHand(k0, x) /\ Width(hand[k0].n - hand[k0].skip) = 2
    IN IF GapCountsHand /\ back THEN 2 ELSE Max(Width(count[x]), Width(high))

Init ==
    /\ q = [m \in Links |-> <<>>]
    /\ hand = [m \in Links |-> None]
    /\ up = Links
    /\ home \in [Chans -> Links]
    \* A channel starts anywhere on the ring, a lap on so that the number before it is one too.
    /\ \E start \in Ring .. 2 * Ring - 1 : count = [x \in Chans |-> start]
    /\ left = [x \in Chans |-> <<>>]
    /\ laid = 0
    /\ fits = TRUE

\* The link x is laid on: its own while that stands, any other of those that stand after it.
Lays(x, m) == m \in up /\ (home[x] \in up => m = home[x])

Lay(x, m, skip) ==
    /\ laid < Frames
    /\ Lays(x, m)
    /\ Len(q[m]) < Queue
    /\ laid' = laid + 1
    /\ home' = [home EXCEPT ![x] = m]
    /\ q' = [q EXCEPT ![m] = Append(@,
                [kind |-> "frame", chan |-> x, id |-> laid + 1, skip |-> skip,
                 n |-> IF AtWrite THEN 0 ELSE count[x] + skip,
                 gap |-> GapOf(m, x, 1 + skip)])]
    /\ count' = IF AtWrite THEN count ELSE [count EXCEPT ![x] = @ + skip + 1]
    /\ UNCHANGED <<hand, up, left, fits>>

\* A KeepAlive said on x: it takes no number.
LaySay(x, m) ==
    /\ SayOnMany \/ Cardinality(Links) = 1
    /\ laid < Frames
    /\ Lays(x, m)
    /\ Len(q[m]) < Queue
    /\ laid' = laid + 1
    /\ home' = [home EXCEPT ![x] = m]
    /\ q' = [q EXCEPT ![m] = Append(@,
                [kind |-> "say", chan |-> x, id |-> laid + 1, skip |-> 0, n |-> count[x] - 1,
                 gap |-> 2])]
    /\ UNCHANGED <<hand, up, count, left, fits>>

\* A record that waits is given up: its time was up.
GiveUp(m, i) ==
    /\ i \in 1 .. Len(q[m])
    /\ q' = [q EXCEPT ![m] = SubSeq(@, 1, i - 1) \o SubSeq(@, i + 1, Len(@))]
    /\ UNCHANGED <<hand, up, home, count, left, laid, fits>>

\* The writer of m takes up the first record and numbers it.
Take(m) ==
    /\ m \in up
    /\ hand[m].kind = "none"
    /\ q[m] /= <<>>
    /\ LET r == Head(q[m])
           n == IF r.kind = "say" THEN (IF SaidByWriter THEN count[r.chan] - 1 ELSE r.n)
                ELSE IF AtWrite THEN count[r.chan] + r.skip
                ELSE r.n
       IN /\ hand' = [hand EXCEPT ![m] = [r EXCEPT !.n = n]]
          /\ count' = IF r.kind = "frame" /\ AtWrite THEN [count EXCEPT ![r.chan] = n + 1]
                      ELSE count
          /\ fits' = (fits /\ Width(n) <= r.gap)
    /\ q' = [q EXCEPT ![m] = Tail(@)]
    /\ UNCHANGED <<up, home, left, laid>>

\* The link took of it: it left.
Leaves(m) ==
    /\ m \in up
    /\ hand[m].kind /= "none"
    /\ LET r == hand[m]
       IN left' = [left EXCEPT ![r.chan] =
              Append(@, [kind |-> r.kind, on |-> m, id |-> r.id, skip |-> r.skip, n |-> r.n])]
    /\ hand' = [hand EXCEPT ![m] = None]
    /\ UNCHANGED <<q, up, home, count, laid, fits>>

\* The counts once r, of which nothing was taken, is dropped.
Returned(r) ==
    IF r.kind = "frame" /\ AtWrite /\ GiveBack /\ (LastOnly => count[r.chan] = r.n + 1)
    THEN [count EXCEPT ![r.chan] = @ - 1 - r.skip]
    ELSE count

\* The link took nothing of it and its time was up, or its link ended.
DropHand(m) ==
    /\ hand[m].kind /= "none"
    /\ count' = Returned(hand[m])
    /\ hand' = [hand EXCEPT ![m] = None]
    /\ UNCHANGED <<q, up, home, left, laid, fits>>

\* The link ends. What waits is lost; its writer drops the record in its hand in a step of its own,
\* after another link may have written the channel.
End(m) ==
    /\ m \in up
    /\ up /= {m}
    /\ up' = up \ {m}
    /\ q' = [q EXCEPT ![m] = <<>>]
    /\ UNCHANGED <<hand, home, count, left, laid, fits>>

Next ==
    \/ \E x \in Chans, m \in Links : (\E skip \in {0, 1} : Lay(x, m, skip)) \/ LaySay(x, m)
    \/ \E m \in Links : Take(m) \/ Leaves(m) \/ DropHand(m) \/ End(m)
                         \/ (\E i \in 1 .. Queue : GiveUp(m, i))

Spec == Init /\ [][Next]_vars

Numbered(x) == SelectSeq(left[x], LAMBDA r : r.kind = "frame")

NoHole ==
    \A x \in Chans :
        LET s == Numbered(x)
        IN \A i \in 2 .. Len(s) :
               s[i].on = s[i - 1].on => s[i].n = s[i - 1].n + 1 + s[i].skip

Rises ==
    \A x \in Chans :
        LET s == Numbered(x) IN \A i \in 2 .. Len(s) : s[i].n > s[i - 1].n

InOrder ==
    \A x \in Chans : \A i \in 2 .. Len(left[x]) : left[x][i].id > left[x][i - 1].id

SaysLast ==
    \A x \in Chans : \A i \in 2 .. Len(left[x]) :
        left[x][i].kind = "say" /\ left[x][i].on = left[x][i - 1].on
            => left[x][i].n = left[x][i - 1].n

Fits == fits
=============================================================================
