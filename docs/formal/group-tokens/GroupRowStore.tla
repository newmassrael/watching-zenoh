---------------------------- MODULE GroupRowStore ----------------------------
(***************************************************************************)
(* The store of the rows a node of a group keeps of the others, where      *)
(* there are fewer rows than nodes (level 2 of SCE ADR 0115, D2). A        *)
(* design: no build holds it whole yet.                                    *)
(*                                                                         *)
(* The store knows three kinds of row, and gives one to a node it holds    *)
(* none for in this order: a free one, one in doubt past the time it is    *)
(* kept for, one in doubt still kept. The row of a node that stands is     *)
(* given to nobody, and where all are such the new node is refused.        *)
(* Refines says what follows: short of rows, the table does what an ample  *)
(* one does, but for forgetting nodes in doubt.                            *)
(*                                                                         *)
(* Each constant that is a part of the store can be switched off, and TLC  *)
(* must then find a violation.                                             *)
(*                                                                         *)
(* Not modelled: a table that grows, which has a free row as long as it    *)
(* does; two rows of one node at two addresses, which are given away with  *)
(* the node they are of.                                                   *)
(***************************************************************************)
EXTENDS Integers

CONSTANTS
    Nodes,     \* numbers from 1
    Rows,
    Standing,  \* the row of a node that stands is given to nobody
    InOrder,   \* the kinds are gone through in their order
    Drops      \* a row given away takes nothing of its node along

VARIABLES rows

vars == rows

Nobody == 0
Free == [of |-> Nobody, at |-> "free", past |-> FALSE, right |-> FALSE, tokens |-> Nobody]

Init == rows = [r \in Rows |-> Free]

FreeRows == {r \in Rows : rows[r].at = "free"}
PastRows == {r \in Rows : rows[r].at = "doubt" /\ rows[r].past}
KeptRows == {r \in Rows : rows[r].at = "doubt" /\ ~rows[r].past}

ToGive ==
    LET kinds == IF ~InOrder THEN FreeRows \cup PastRows \cup KeptRows
                 ELSE IF FreeRows # {} THEN FreeRows
                 ELSE IF PastRows # {} THEN PastRows
                 ELSE KeptRows
    IN IF kinds = {} /\ ~Standing THEN Rows ELSE kinds

\* A JOIN of n. Where no row can be given it is refused, and nothing changes.
Join(n) ==
    \/ \E r \in Rows : /\ rows[r].of = n /\ rows[r].at = "doubt"
                       /\ rows' = [rows EXCEPT ![r].at = "in", ![r].past = FALSE]
    \/ /\ \A r \in Rows : rows[r].of # n
       /\ \E r \in ToGive :
            rows' = [rows EXCEPT ![r] = IF Drops THEN [Free EXCEPT !.of = n, !.at = "in"]
                                        ELSE [@ EXCEPT !.of = n, !.at = "in", !.past = FALSE]]

In(r, n) == rows[r].of = n /\ rows[r].at = "in"

Whole(n) == \E r \in Rows : In(r, n) /\ rows' = [rows EXCEPT ![r].right = TRUE, ![r].tokens = n]
Hole(n) == \E r \in Rows : In(r, n) /\ rows' = [rows EXCEPT ![r].right = FALSE]
Lapse(n) == \E r \in Rows : In(r, n) /\ rows' = [rows EXCEPT ![r].at = "doubt"]
Close(n) == \E r \in Rows : rows[r].of = n /\ rows' = [rows EXCEPT ![r] = Free]

\* The time a row in doubt is kept for is over.
Pass(r) == /\ rows[r].at = "doubt" /\ ~rows[r].past
           /\ rows' = [rows EXCEPT ![r].past = TRUE]

Next == \/ \E n \in Nodes : Join(n) \/ Whole(n) \/ Hole(n) \/ Lapse(n) \/ Close(n)
        \/ \E r \in Rows : Pass(r)

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
Given(r) == rows'[r].of \notin {Nobody, rows[r].of}

\* A row is given to another node only where its own does not stand.
StandingKept == [][\A r \in Rows : Given(r) => rows[r].at # "in"]_vars

\* One in doubt that is still kept is given only where there is no other.
KeptLast == [][\A r \in Rows : Given(r) /\ r \in KeptRows => FreeRows \cup PastRows = {}]_vars

Of(n) == {r \in Rows : rows[r].of = n}
Its(n) == CHOOSE r \in Of(n) : TRUE

Service == INSTANCE GroupRowService WITH
    at <- [n \in Nodes |-> IF Of(n) = {} THEN "none" ELSE rows[Its(n)].at],
    right <- [n \in Nodes |-> IF Of(n) = {} THEN FALSE ELSE rows[Its(n)].right],
    copy <- [n \in Nodes |-> IF Of(n) = {} THEN Nobody ELSE rows[Its(n)].tokens]

Refines == Service!Spec

=============================================================================
