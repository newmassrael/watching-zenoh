---- MODULE AppTransportProofBase ----
(***************************************************************************)
(* What the TLAPS proofs of AppTransport assume: the constants' types and  *)
(* that every part is in, with WritableMark = "flag", as the holding       *)
(* configurations set them.                                                *)
(***************************************************************************)
EXTENDS AppTransport, TLAPS

PartsIn ==
    /\ SeeWritables = TRUE /\ ResumeAtOffset = TRUE /\ OneCallPerLink = TRUE
    /\ RefuseTakesNothing = TRUE /\ DrainedAtHalf = TRUE /\ NoCloseOnGone = TRUE
    /\ FreeWhenNoCallOut = TRUE /\ ReleaseOwesNoDrained = TRUE /\ WritableMark = "flag"
    /\ AcceptOnlyOnUpListener = TRUE /\ ReleaseAcceptedWithListener = TRUE
    /\ ListenerCarriesNothing = TRUE /\ OneLender = TRUE /\ KeepLentRow = TRUE

ASSUME Assumptions ==
    /\ Datagram \subseteq Links /\ MaxOut \in Nat /\ MaxIn \in Nat /\ Queue \in Nat \ {0}
    /\ MaxBlocks \in Nat /\ MaxSpurious \in Nat /\ WrapAt \in Nat \ {0}
    /\ NoLink \notin Links /\ PartsIn
    /\ Listeners \subseteq Links /\ Accepts \subseteq Links /\ Listeners \cap Accepts = {}
    /\ Listeners \cap Datagram = {} /\ AcceptedOn \in [Accepts -> Listeners]
    /\ Coop \in BOOLEAN

Safety == OffsetIsTaken /\ HandedIsGiven /\ OneCall /\ BlockedOwed /\ CloseOnce /\ NothingOnFreed
          /\ OfferFromTaken /\ LentRowHeld

====
