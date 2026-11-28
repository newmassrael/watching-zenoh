---- MODULE ConnEventsService ----
(***************************************************************************)
(* What a listener of a session's connection events may rely on, with no   *)
(* mechanism (docs/adr/0115, D1 of SCE): the attach and the detach of the  *)
(* faces (peers and links) of a pico C ABI session, told to every listener *)
(* registered for them.                                                    *)
(*                                                                         *)
(* A face sits at a place. The engine reports each change of a place, an   *)
(* attach where no face is attached and a detach where one is, and gives   *)
(* it the next number of one sequence: made[i] is the change numbered i.   *)
(* A change is announced once it is given out to the listeners registered  *)
(* then; changes are announced in the order of their numbers, and          *)
(* announced counts how many are.                                          *)
(*                                                                         *)
(* A listener registers at one instant, between two announcements          *)
(* (from[l], the number announced then). Before its registration returns   *)
(* it is handed its history, a place at a time in any order of the places: *)
(* for every place whose face is attached as the announced changes stand,  *)
(* the attach that put it there. After that it is handed every change      *)
(* announced after its registration. Owed(l) is both, in number order. A   *)
(* listener is handed each change of one place in the order of Owed(l),    *)
(* and nothing else: no change twice, none it is not owed, none before an  *)
(* earlier change of its place it is owed. The order of the changes of two *)
(* places is not promised.                                                 *)
(*                                                                         *)
(* A listener may be undeclared once its registration returned: from then  *)
(* it is handed nothing more, and what it was handed is a prefix of what   *)
(* it was owed (kept[l], the length then). The session may be closed:      *)
(* every listener is then undeclared at once, and nothing happens after.   *)
(*                                                                         *)
(* That every change owed is handed out in the end is progress, the        *)
(* protocol's (Delivered in ConnEvents) under its fairness; this module    *)
(* says what may not happen, and nothing of when.                          *)
(*                                                                         *)
(* Taken as given: a face's place is its identity, so a place attached     *)
(* again holds a new face.                                                 *)
(***************************************************************************)
EXTENDS Integers, Sequences, FiniteSets, Apalache

CONSTANTS
    \* the places a face is attached at
    \* @type: Set(Str);
    Places,
    \* the listeners that may register
    \* @type: Set(Str);
    Listeners,
    \* the most changes the engine reports
    \* @type: Int;
    MaxChanges

VARIABLES
    \* every change the engine reported, in the order of its number: the number of a change is
    \* its index
    \* @type: Seq({place: Str, kind: Str});
    made,
    \* how many changes are announced: those numbered 1 to announced
    \* @type: Int;
    announced,
    \* for each listener, how many changes were announced when it registered, or -1 before
    \* @type: Str -> Int;
    from,
    \* for each listener, the numbers of the changes handed to it, in the order handed
    \* @type: Str -> Seq(Int);
    received,
    \* for each listener, the places whose history it has still to be handed; empty once its
    \* registration returned, and before it registered
    \* @type: Str -> Set(Str);
    walking,
    \* for each listener, the length of what it was handed when it was undeclared, or -1
    \* @type: Str -> Int;
    kept,
    \* whether the session is closed
    \* @type: Bool;
    closed

vars == <<made, announced, from, received, walking, kept, closed>>

Kinds == {"attach", "detach"}

\* Every set of numbers below is drawn from 1..MaxChanges and cut at a length, not from a range
\* that ends at one: Apalache bounds a range by its constant ends alone.

\* Whether a face is attached at place p: its changes alternate from an attach.
\* @type: (Str) => Bool;
Up(p) == Cardinality({i \in 1..MaxChanges : i <= Len(made) /\ made[i].place = p}) % 2 = 1

\* A number itself: the function `Upto` is made of, named so that its type is one.
\* @type: (Int) => Int;
Same(i) == i

\* The numbers 1..MaxChanges in order, to select from.
\* @type: Seq(Int);
Upto == MkSeq(MaxChanges, Same)

\* The changes numbered in S, in the order of their numbers.
\* @type: (Set(Int)) => Seq(Int);
BySeq(S) == SelectSeq(Upto, LAMBDA i : i \in S)

\* The changes of place p in the sequence of numbers s.
\* @type: (Seq(Int), Str) => Seq(Int);
OfPlace(s, p) == SelectSeq(s, LAMBDA i : made[i].place = p)

\* The attaches among the first n changes after which their place changed no more within
\* them: the faces attached as those changes stand, each by the attach that put it there.
\* @type: (Int) => Set(Int);
ReplayOf(n) ==
    {i \in 1..MaxChanges :
        /\ i <= n
        /\ made[i].kind = "attach"
        /\ \A j \in 1..MaxChanges : (i < j /\ j <= n) => made[j].place # made[i].place}

\* The history of place p for a listener registered at n: the attach of the face attached at p
\* as the first n changes stand, or nothing.
\* @type: (Int, Str) => Set(Int);
ReplayAt(n, p) == {i \in ReplayOf(n) : made[i].place = p}

\* What listener l is owed: its history, then every change announced after it registered.
\* @type: (Str) => Set(Int);
OwedSet(l) == ReplayOf(from[l]) \cup {i \in 1..MaxChanges : from[l] < i /\ i <= Len(made)}

\* @type: (Str) => Seq(Int);
Owed(l) == BySeq(OwedSet(l))

\* @type: (Seq(Int), Seq(Int)) => Bool;
IsPrefix(a, b) == Len(a) <= Len(b) /\ a = SubSeq(b, 1, Len(a))

Init ==
    /\ made = <<>>
    /\ announced = 0
    /\ from = [l \in Listeners |-> -1]
    /\ received = [l \in Listeners |-> <<>>]
    /\ walking = [l \in Listeners |-> {}]
    /\ kept = [l \in Listeners |-> -1]
    /\ closed = FALSE

\* The engine reports a change of place p: an attach where no face is attached, a detach
\* where one is.
\* @type: (Str) => Bool;
Change(p) ==
    /\ ~closed
    /\ Len(made) < MaxChanges
    /\ made' = Append(made, [place |-> p, kind |-> IF Up(p) THEN "detach" ELSE "attach"])
    /\ UNCHANGED <<announced, from, received, walking, kept, closed>>

\* The next change in number is announced.
Announce ==
    /\ ~closed
    /\ announced < Len(made)
    /\ announced' = announced + 1
    /\ UNCHANGED <<made, from, received, walking, kept, closed>>

\* Listener l registers: its registration point is fixed, and its history is still to hand.
\* @type: (Str) => Bool;
RegisterBegin(l) ==
    /\ ~closed
    /\ from[l] = -1
    /\ from' = [from EXCEPT ![l] = announced]
    /\ walking' = [walking EXCEPT ![l] = Places]
    /\ UNCHANGED <<made, announced, received, kept, closed>>

\* Listener l is handed the history of place p; its registration returns once no place is left.
\* @type: (Str, Str) => Bool;
HistoryStep(l, p) ==
    /\ ~closed
    /\ p \in walking[l]
    /\ received' = [received EXCEPT ![l] = @ \o BySeq(ReplayAt(from[l], p))]
    /\ walking' = [walking EXCEPT ![l] = @ \ {p}]
    /\ UNCHANGED <<made, announced, from, kept, closed>>

\* Listener l, registered and not undeclared, is handed the next change of place p it is
\* owed, once that is announced.
\* @type: (Str, Str) => Bool;
Receive(l, p) ==
    LET o == OfPlace(Owed(l), p)
        r == OfPlace(received[l], p)
    IN
    /\ ~closed
    /\ from[l] >= 0
    /\ walking[l] = {}
    /\ kept[l] < 0
    /\ Len(r) < Len(o)
    /\ o[Len(r) + 1] <= announced
    /\ received' = [received EXCEPT ![l] = Append(@, o[Len(r) + 1])]
    /\ UNCHANGED <<made, announced, from, walking, kept, closed>>

\* Listener l, whose registration returned, is undeclared.
\* @type: (Str) => Bool;
Undeclare(l) ==
    /\ ~closed
    /\ from[l] >= 0
    /\ walking[l] = {}
    /\ kept[l] < 0
    /\ kept' = [kept EXCEPT ![l] = Len(received[l])]
    /\ UNCHANGED <<made, announced, from, received, walking, closed>>

\* The session is closed: every listener not undeclared is undeclared with what it holds.
\* @type: Bool;
Close ==
    /\ ~closed
    /\ closed' = TRUE
    /\ kept' = [l \in Listeners |-> IF kept[l] < 0 THEN Len(received[l]) ELSE kept[l]]
    /\ UNCHANGED <<made, announced, from, received, walking>>

Next ==
    \/ \E p \in Places : Change(p)
    \/ Announce
    \/ \E l \in Listeners : RegisterBegin(l) \/ Undeclare(l)
    \/ \E l \in Listeners, p \in Places : HistoryStep(l, p) \/ Receive(l, p)
    \/ Close

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
\* What follows of every behaviour of Spec, the sentences a listener reads.

\* A listener is handed nothing before it registers, and of each place what it is owed, in
\* order, with nothing between: no loss before a change it is handed, no change out of order.
InOrder ==
    \A l \in Listeners :
        IF from[l] < 0
          THEN received[l] = <<>>
          ELSE \A p \in Places : IsPrefix(OfPlace(received[l], p), OfPlace(Owed(l), p))

\* No listener is handed a change twice.
AtMostOnce ==
    \A l \in Listeners : \A j, k \in DOMAIN received[l] : j # k => received[l][j] # received[l][k]

\* A listener undeclared, or closed with the session, is handed nothing more.
NothingAfterGone == \A l \in Listeners : kept[l] >= 0 => Len(received[l]) = kept[l]
====
