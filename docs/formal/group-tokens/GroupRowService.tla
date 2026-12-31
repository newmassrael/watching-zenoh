--------------------------- MODULE GroupRowService ---------------------------
(***************************************************************************)
(* What a node of a group remembers of each other one, as if every node    *)
(* had a row of its own, but that one it doubts may be forgotten at any    *)
(* time (level 1 of SCE ADR 0115, D1). GroupMemberKnowledge stands on      *)
(* this: its one member is asked for by a row that is given away at any    *)
(* time it is in doubt, and at no other.                                   *)
(*                                                                         *)
(* A node that was forgotten is one never met: it is asked anew, and holds *)
(* nothing of another's.                                                   *)
(***************************************************************************)
EXTENDS Integers

CONSTANTS Nodes  \* numbers from 1

VARIABLES at,     \* none, in or doubt, for each node
          right,  \* its copy is known to be right
          copy    \* whose tokens the row holds: nobody's, its own or another's

vars == <<at, right, copy>>

None == 0

Init == /\ at = [n \in Nodes |-> "none"]
        /\ right = [n \in Nodes |-> FALSE]
        /\ copy = [n \in Nodes |-> None]

\* Every node of others is forgotten, and n is left as said.
Leaves(n, others, now, known, of) ==
    /\ at' = [m \in Nodes |-> IF m = n THEN now ELSE IF m \in others THEN "none" ELSE at[m]]
    /\ right' = [m \in Nodes |-> IF m = n THEN known ELSE IF m \in others THEN FALSE ELSE right[m]]
    /\ copy' = [m \in Nodes |-> IF m = n THEN of ELSE IF m \in others THEN None ELSE copy[m]]

Doubted == {m \in Nodes : at[m] = "doubt"}

Meet(n) == at[n] = "none" /\ \E others \in SUBSET Doubted : Leaves(n, others, "in", FALSE, None)

Return(n) == at[n] = "doubt" /\ Leaves(n, {}, "in", right[n], copy[n])

Whole(n) == at[n] = "in" /\ Leaves(n, {}, "in", TRUE, n)

Hole(n) == at[n] = "in" /\ Leaves(n, {}, "in", FALSE, copy[n])

Lapse(n) == at[n] = "in" /\ Leaves(n, {}, "doubt", right[n], copy[n])

Close(n) == at[n] # "none" /\ Leaves(n, {}, "none", FALSE, None)

Next == \E n \in Nodes : \/ Meet(n) \/ Return(n) \/ Whole(n) \/ Hole(n) \/ Lapse(n) \/ Close(n)

Spec == Init /\ [][Next]_vars

=============================================================================
