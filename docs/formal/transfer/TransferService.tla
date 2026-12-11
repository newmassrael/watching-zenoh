---------------------------- MODULE TransferService ----------------------------
(***************************************************************************)
(* What a program that sends messages over a transfer protocol, and the    *)
(* program that receives them, may rely on (level 1 of SCE ADR 0115, D1).  *)
(* No place, id, piece or clock is in it.                                  *)
(*                                                                         *)
(* A message is handed to the receiving program whole at most once, and    *)
(* never after its sender was told it is not there. Its sender is told one *)
(* end of it: released only of a message handed over, not held only of    *)
(* one that was not; unconfirmed, unanswered, aborted and abandoned say    *)
(* nothing of where it is.                                                 *)
(*                                                                         *)
(* Taken as given:                                                         *)
(*   Nothing: it is what the two programs may rely on, and names no        *)
(*   mechanism.                                                            *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS Msgs

Outcomes == {"none", "released", "notheld", "unconfirmed", "unanswered", "aborted", "abandoned"}

VARIABLES delivered,  \* the messages handed to the receiving program, whole
          outcome     \* outcome[m]: the end the sending program was told of m

vars == <<delivered, outcome>>

Init == /\ delivered = {}
        /\ outcome = [m \in Msgs |-> "none"]

Deliver(m) == /\ m \notin delivered
              /\ outcome[m] # "notheld"
              /\ delivered' = delivered \cup {m}
              /\ UNCHANGED outcome

Tell(m, o) == /\ outcome[m] = "none"
              /\ o \in Outcomes \ {"none"}
              /\ o = "released" => m \in delivered
              /\ o = "notheld" => m \notin delivered
              /\ outcome' = [outcome EXCEPT ![m] = o]
              /\ UNCHANGED delivered

Next == \E m \in Msgs : Deliver(m) \/ \E o \in Outcomes : Tell(m, o)

Spec == Init /\ [][Next]_vars

=============================================================================
