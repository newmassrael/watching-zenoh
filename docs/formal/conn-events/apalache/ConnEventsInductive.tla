---- MODULE ConnEventsInductive ----
(***************************************************************************)
(* The module the judge writes beside ConnEvents for the obligations of    *)
(* IndInv (sce-build/src/formal/inductive.rs, start_module), kept here to  *)
(* run Apalache on its own: the step and the implication start from the   *)
(* invariant conjoined with its types.                                     *)
(***************************************************************************)
EXTENDS ConnEvents

\* @type: Bool;
InductiveStart == TypeOK /\ IndInv
====
