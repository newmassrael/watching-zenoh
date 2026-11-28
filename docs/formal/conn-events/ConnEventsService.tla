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
(* it is handed its history: an attach for every place whose face is       *)
(* attached as the announced changes stand, the attach that put it there.  *)
(* After that it is handed every change announced after its registration.  *)
(* Owed(l) is both, in number order. A listener is handed each change of   *)
(* one place in the order of Owed(l), and nothing else: no change twice,   *)
(* none it is not owed, none before an earlier change of its place it is   *)
(* owed. The order of the changes of two places is not promised.           *)
(*                                                                         *)
(* That every change owed is handed out in the end is progress, the        *)
(* protocol's (Delivered in ConnEvents) under its fairness; this module    *)
(* says what may not happen, and nothing of when.                          *)
(*                                                                         *)
(* Taken as given: a listener is never undeclared (an undeclare is not     *)
(* modelled), and a face's place is its identity, so a place attached      *)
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
    received

vars == <<made, announced, from, received>>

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

\* The engine reports a change of place p: an attach where no face is attached, a detach
\* where one is.
\* @type: (Str) => Bool;
Change(p) ==
    /\ Len(made) < MaxChanges
    /\ made' = Append(made, [place |-> p, kind |-> IF Up(p) THEN "detach" ELSE "attach"])
    /\ UNCHANGED <<announced, from, received>>

\* The next change in number is announced.
Announce ==
    /\ announced < Len(made)
    /\ announced' = announced + 1
    /\ UNCHANGED <<made, from, received>>

\* Listener l registers, and is handed its history before the registration returns.
\* @type: (Str) => Bool;
Register(l) ==
    /\ from[l] = -1
    /\ from' = [from EXCEPT ![l] = announced]
    /\ received' = [received EXCEPT ![l] = @ \o BySeq(ReplayOf(announced))]
    /\ UNCHANGED <<made, announced>>

\* Listener l is handed the next change of place p it is owed, once that is announced.
\* @type: (Str, Str) => Bool;
Receive(l, p) ==
    LET o == OfPlace(Owed(l), p)
        r == OfPlace(received[l], p)
    IN
    /\ from[l] >= 0
    /\ Len(r) < Len(o)
    /\ o[Len(r) + 1] <= announced
    /\ received' = [received EXCEPT ![l] = Append(@, o[Len(r) + 1])]
    /\ UNCHANGED <<made, announced, from>>

Next ==
    \/ \E p \in Places : Change(p)
    \/ Announce
    \/ \E l \in Listeners : Register(l)
    \/ \E l \in Listeners, p \in Places : Receive(l, p)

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
====
