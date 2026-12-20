--------------------------- MODULE TimeBaseService ---------------------------
(***************************************************************************)
(* What a reader of a program's time base may rely on (level 1 of SCE ADR *)
(* 0115, D1). No epoch, mark, count, engine or order of drops is in it.    *)
(*                                                                         *)
(* A program installs a time base: a lease of it, and its first hold. A   *)
(* hold is taken again while one stands, and let go of; the lease ends    *)
(* with its last hold, and a lease that ended never stands again. The     *)
(* program's time moves as the program says, back as well as on. A        *)
(* reading is made through a reference of a lease, from its call to its   *)
(* return. One whose lease stands at its return gives the program's time  *)
(* at some instant of the reading, or the latest time a reading of the    *)
(* lease gave before it, whichever is later: the readings of a lease      *)
(* never go back. One whose lease has ended gives Top, past every         *)
(* deadline, and reads no program.                                         *)
(*                                                                         *)
(* Taken as given:                                                         *)
(*   The reader's contract (TimeBaseHold::time): the last hold of a lease  *)
(*     is let go of only when no reading of the lease is open. LastDrop    *)
(*     is enabled only then; what a protocol does to keep it is the        *)
(*     protocol's, and a protocol that cannot refines nothing.             *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS Readers,  \* the threads that read through a reference
          MaxTime   \* the program's latest time; Top is past it

Top == MaxTime + 1

Max(a, b) == IF a >= b THEN a ELSE b

VARIABLES lease,   \* the number of the latest lease; 0 before the first
          holds,   \* the holds of the latest lease; 0 once it ended
          clock,   \* the program's time
          shown,   \* the latest time a reading of the standing lease gave
          ask,     \* ask[t]: the lease the open reading of t reads through; 0 when none is open
          window,  \* window[t]: the program's times since the reading of t was called
          got      \* got[t]: what the last reading of t gave

vars == <<lease, holds, clock, shown, ask, window, got>>

Init == /\ lease = 0
        /\ holds = 0
        /\ clock = 0
        /\ shown = 0
        /\ ask = [t \in Readers |-> 0]
        /\ window = [t \in Readers |-> {}]
        /\ got = [t \in Readers |-> 0]

Install == /\ holds = 0
           /\ lease' = lease + 1
           /\ holds' = 1
           /\ clock' \in 0..MaxTime
           /\ shown' = 0
           /\ UNCHANGED <<ask, window, got>>

Hold == /\ holds > 0
        /\ holds' = holds + 1
        /\ UNCHANGED <<lease, clock, shown, ask, window, got>>

Drop == /\ holds > 1
        /\ holds' = holds - 1
        /\ UNCHANGED <<lease, clock, shown, ask, window, got>>

LastDrop == /\ holds = 1
            /\ \A t \in Readers : ask[t] # lease
            /\ holds' = 0
            /\ shown' = 0
            /\ UNCHANGED <<lease, clock, ask, window, got>>

SetClock(c) == /\ holds > 0
               /\ clock' = c
               /\ window' = [t \in Readers |-> IF ask[t] # 0 THEN window[t] \cup {c} ELSE window[t]]
               /\ UNCHANGED <<lease, holds, shown, ask, got>>

ReadBegin(t, l) == /\ ask[t] = 0
                   /\ ask' = [ask EXCEPT ![t] = l]
                   /\ window' = [window EXCEPT ![t] = {clock}]
                   /\ UNCHANGED <<lease, holds, clock, shown, got>>

ReadEnd(t) ==
    /\ ask[t] # 0
    /\ IF holds > 0 /\ ask[t] = lease
         THEN \E c \in window[t] :
                 /\ got' = [got EXCEPT ![t] = Max(shown, c)]
                 /\ shown' = Max(shown, c)
         ELSE /\ got' = [got EXCEPT ![t] = Top]
              /\ UNCHANGED shown
    /\ ask' = [ask EXCEPT ![t] = 0]
    /\ window' = [window EXCEPT ![t] = {}]
    /\ UNCHANGED <<lease, holds, clock>>

Next == \/ Install \/ Hold \/ Drop \/ LastDrop
        \/ \E c \in 0..MaxTime : SetClock(c)
        \/ \E t \in Readers :
              \/ ReadEnd(t)
              \/ \E l \in 1..lease : ReadBegin(t, l)

Spec == Init /\ [][Next]_vars

=============================================================================
