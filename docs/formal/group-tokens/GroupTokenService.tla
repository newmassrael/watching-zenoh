-------------------------- MODULE GroupTokenService --------------------------
(***************************************************************************)
(* What a liveliness subscriber of one node of a group may rely on of the  *)
(* tokens it is told of another (level 1 of SCE ADR 0115, D1). No          *)
(* datagram, ask, answer, number or row is in it.                          *)
(*                                                                         *)
(*   A token it is told alive was declared.                                *)
(*   A token it was told alive, and that stands, is told gone only with    *)
(*     every other of its node, as the subscriber comes to doubt the node. *)
(*                                                                         *)
(* A doubt may be wrong: no node can tell one that died from one it does   *)
(* not hear. When a token is told is the protocol's to state, as progress. *)
(***************************************************************************)
CONSTANTS Tokens  \* the tokens the other node may declare

VARIABLES ever,   \* the tokens it declared, in whichever life
          live,   \* those that stand and that the subscriber was given word of
          held,   \* those the subscriber is told alive
          doubt   \* it holds the node for gone, and may be wrong

vars == <<ever, live, held, doubt>>

\* It may have declared some before the subscriber was there.
Init == /\ ever \subseteq Tokens
        /\ live = {}
        /\ held = {}
        /\ doubt = FALSE

Declared == /\ ever \subseteq ever'
            /\ ever' \subseteq Tokens
            /\ live' \subseteq ever'
            /\ held' \subseteq ever'

NoneCut == (live \cap live') \cap (held \ held') = {}

Doubted == doubt' /\ held' = {}

Next == Declared /\ (NoneCut \/ Doubted)

Spec == Init /\ [][Next]_vars

=============================================================================
