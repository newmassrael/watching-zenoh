---- MODULE AppTransportRefinement ----
(***************************************************************************)
(* TLAPS proof that AppTransport refines AppTransportService (Refines),    *)
(* for every set of links and writers and every bound, with every part in  *)
(* and WritableMark = "flag": the protocol's initial state is the          *)
(* promise's under the mapping of AppTransport.tla (AbsSt, AbsCall,        *)
(* AbsCloseCalled, AbsDrainOwed), and each step of the protocol is a step  *)
(* of the promise or leaves the mapped state as it was.                    *)
(*                                                                         *)
(* The step is proved from IndInv (AppTransportProof.tla) and RefInv, the  *)
(* six facts of AppTransport.tla the promise's guards read; RefInv is      *)
(* proved inductive given IndInv. Each action's two steps are THEOREMs of *)
(* a module of its own (AppTransportRefStep<Action>): the mapped value of  *)
(* the link the action is on before and after, every other link's kept,  *)
(* and both lifted to the four mapped functions.                           *)
(* Each SMT obligation is bounded by a deterministic z3 rlimit budget,     *)
(* USE SMTT("r10") below (30,000,000), never by a wall-clock timeout.      *)
(***************************************************************************)
EXTENDS AppTransportProof, AppTransportRefStepReserve, AppTransportRefStepWrite,
        AppTransportRefStepOpenCall, AppTransportRefStepOpenHeard, AppTransportRefStepSessionRead,
        AppTransportRefStepRelease, AppTransportRefStepHostTakeClose,
        AppTransportRefStepHostTakeDrained, AppTransportRefStepProgramOpenReturns,
        AppTransportRefStepProgramCloseReturns, AppTransportRefStepProgramDrainedReturns,
        AppTransportRefStepConnected, AppTransportRefStepProgramClosed, AppTransportRefStepWritable,
        AppTransportRefStepHand, AppTransportRefStepBeginSend,
        AppTransportRefStepProgramSendReturns, AppTransportRefStepSendAnswered,
        AppTransportRefStepHostCall, AppTransportRefStepAccept, AppTransportRefStepTakeAccept,
        AppTransportRefStepLend, AppTransportRefStepCoopBeginSend,
        AppTransportRefStepCoopSendAnswered, AppTransportRefStepGiveBack

USE SMTT("r10")

THEOREM InitRefInv == Init => RefInv
  BY DEF Init, RefInv, R1, R2, R3, R4, R5, R6, OnLink, SendHeld, IdleTicket

THEOREM StepRefInv == IndInv /\ RefInv /\ [Next]_vars => RefInv'
<1> SUFFICES ASSUME IndInv, RefInv, [Next]_vars PROVE RefInv'
  OBVIOUS
<1>1. CASE UNCHANGED vars
  BY <1>1, Assumptions DEF PartsIn, IndInv, IndRest, TypeOK, vars, tableV, callV, hostV, sessV, progV, ghostV, inV, RefInv, R1, R2, R3, R4, R5, R6, OnLink, SendHeld
<1>2. ASSUME NEW L \in Links, Reserve(L) PROVE RefInv'
  BY <1>2, RefInvStepReserve
<1>3. ASSUME NEW L \in Links, Write(L) PROVE RefInv'
  BY <1>3, RefInvStepWrite
<1>4. ASSUME NEW L \in Links, OpenCall(L) PROVE RefInv'
  BY <1>4, RefInvStepOpenCall
<1>5. ASSUME NEW L \in Links, OpenHeard(L) PROVE RefInv'
  BY <1>5, RefInvStepOpenHeard
<1>6. ASSUME NEW L \in Links, SessionRead(L) PROVE RefInv'
  BY <1>6, RefInvStepSessionRead
<1>7. ASSUME NEW L \in Links, Release(L) PROVE RefInv'
  BY <1>7, RefInvStepRelease
<1>8. ASSUME NEW L \in Links, HostTakeClose(L) PROVE RefInv'
  BY <1>8, RefInvStepHostTakeClose
<1>9. ASSUME NEW L \in Links, HostTakeDrained(L) PROVE RefInv'
  BY <1>9, RefInvStepHostTakeDrained
<1>10. ASSUME NEW L \in Links, ProgramOpenReturns(L) PROVE RefInv'
  BY <1>10, RefInvStepProgramOpenReturns
<1>11. ASSUME NEW L \in Links, ProgramCloseReturns(L) PROVE RefInv'
  BY <1>11, RefInvStepProgramCloseReturns
<1>12. ASSUME NEW L \in Links, ProgramDrainedReturns(L) PROVE RefInv'
  BY <1>12, RefInvStepProgramDrainedReturns
<1>13. ASSUME NEW L \in Links, Connected(L) PROVE RefInv'
  BY <1>13, RefInvStepConnected
<1>14. ASSUME NEW L \in Links, ProgramClosed(L) PROVE RefInv'
  BY <1>14, RefInvStepProgramClosed
<1>15. ASSUME NEW L \in Links, Writable(L) PROVE RefInv'
  BY <1>15, RefInvStepWritable
<1>16. ASSUME NEW L \in Links, Hand(L) PROVE RefInv'
  BY <1>16, RefInvStepHand
<1>17. ASSUME NEW w \in Writers, NEW l \in Links, BeginSend(w, l) PROVE RefInv'
  BY <1>17, RefInvStepBeginSend
<1>18. ASSUME NEW w \in Writers, ProgramSendReturns(w) PROVE RefInv'
  BY <1>18, RefInvStepProgramSendReturns
<1>19. ASSUME NEW w \in Writers, SendAnswered(w) PROVE RefInv'
  BY <1>19, RefInvStepSendAnswered
<1>20. ASSUME HostCall PROVE RefInv'
  BY <1>20, RefInvStepHostCall
<1>21. ASSUME NEW L \in Links, Accept(L) PROVE RefInv'
  BY <1>21, RefInvStepAccept
<1>22. ASSUME NEW L \in Links, TakeAccept(L) PROVE RefInv'
  BY <1>22, RefInvStepTakeAccept
<1>23. ASSUME NEW w \in Writers, NEW l \in Links, Lend(w, l) PROVE RefInv'
  BY <1>23, RefInvStepLend
<1>24. ASSUME NEW w \in Writers, CoopBeginSend(w) PROVE RefInv'
  BY <1>24, RefInvStepCoopBeginSend
<1>25. ASSUME NEW w \in Writers, CoopSendAnswered(w) PROVE RefInv'
  BY <1>25, RefInvStepCoopSendAnswered
<1>26. ASSUME NEW w \in Writers, GiveBack(w) PROVE RefInv'
  BY <1>26, RefInvStepGiveBack
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6, <1>7, <1>8, <1>9, <1>10, <1>11, <1>12, <1>13, <1>14, <1>15, <1>16, <1>17, <1>18, <1>19, <1>20, <1>21, <1>22, <1>23, <1>24, <1>25, <1>26 DEF Next

THEOREM SpecInv == Spec => [](IndInv /\ RefInv)
<1>1. Init => IndInv /\ RefInv
  BY InitIndInv, InitRefInv
<1>2. IndInv /\ RefInv /\ [Next]_vars => (IndInv /\ RefInv)'
  BY StepIndInv, StepRefInv
<1>. QED
  BY <1>1, <1>2, PTL DEF Spec

THEOREM InitRef == Init => S!Init
  BY Assumptions DEF Init, S!Init, AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed, StOf, CallOf, DrainOwedOf, IdleTicket

THEOREM StepRef == IndInv /\ RefInv /\ [Next]_vars => [S!Next]_S!vars
<1> SUFFICES ASSUME IndInv, RefInv, [Next]_vars PROVE [S!Next]_S!vars
  OBVIOUS
<1>1. CASE UNCHANGED vars
  BY <1>1, Assumptions DEF PartsIn, IndInv, IndRest, TypeOK, vars, tableV, callV, hostV, sessV, progV, ghostV, inV, S!vars, AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed, StOf, CallOf, DrainOwedOf
<1>2. ASSUME NEW L \in Links, Reserve(L) PROVE [S!Next]_S!vars
  BY <1>2, RefStepReserve
<1>3. ASSUME NEW L \in Links, Write(L) PROVE [S!Next]_S!vars
  BY <1>3, RefStepWrite
<1>4. ASSUME NEW L \in Links, OpenCall(L) PROVE [S!Next]_S!vars
  BY <1>4, RefStepOpenCall
<1>5. ASSUME NEW L \in Links, OpenHeard(L) PROVE [S!Next]_S!vars
  BY <1>5, RefStepOpenHeard
<1>6. ASSUME NEW L \in Links, SessionRead(L) PROVE [S!Next]_S!vars
  BY <1>6, RefStepSessionRead
<1>7. ASSUME NEW L \in Links, Release(L) PROVE [S!Next]_S!vars
  BY <1>7, RefStepRelease
<1>8. ASSUME NEW L \in Links, HostTakeClose(L) PROVE [S!Next]_S!vars
  BY <1>8, RefStepHostTakeClose
<1>9. ASSUME NEW L \in Links, HostTakeDrained(L) PROVE [S!Next]_S!vars
  BY <1>9, RefStepHostTakeDrained
<1>10. ASSUME NEW L \in Links, ProgramOpenReturns(L) PROVE [S!Next]_S!vars
  BY <1>10, RefStepProgramOpenReturns
<1>11. ASSUME NEW L \in Links, ProgramCloseReturns(L) PROVE [S!Next]_S!vars
  BY <1>11, RefStepProgramCloseReturns
<1>12. ASSUME NEW L \in Links, ProgramDrainedReturns(L) PROVE [S!Next]_S!vars
  BY <1>12, RefStepProgramDrainedReturns
<1>13. ASSUME NEW L \in Links, Connected(L) PROVE [S!Next]_S!vars
  BY <1>13, RefStepConnected
<1>14. ASSUME NEW L \in Links, ProgramClosed(L) PROVE [S!Next]_S!vars
  BY <1>14, RefStepProgramClosed
<1>15. ASSUME NEW L \in Links, Writable(L) PROVE [S!Next]_S!vars
  BY <1>15, RefStepWritable
<1>16. ASSUME NEW L \in Links, Hand(L) PROVE [S!Next]_S!vars
  BY <1>16, RefStepHand
<1>17. ASSUME NEW w \in Writers, NEW l \in Links, BeginSend(w, l) PROVE [S!Next]_S!vars
  BY <1>17, RefStepBeginSend
<1>18. ASSUME NEW w \in Writers, ProgramSendReturns(w) PROVE [S!Next]_S!vars
  BY <1>18, RefStepProgramSendReturns
<1>19. ASSUME NEW w \in Writers, SendAnswered(w) PROVE [S!Next]_S!vars
  BY <1>19, RefStepSendAnswered
<1>20. ASSUME HostCall PROVE [S!Next]_S!vars
  BY <1>20, RefStepHostCall
<1>21. ASSUME NEW L \in Links, Accept(L) PROVE [S!Next]_S!vars
  BY <1>21, RefStepAccept
<1>22. ASSUME NEW L \in Links, TakeAccept(L) PROVE [S!Next]_S!vars
  BY <1>22, RefStepTakeAccept
<1>23. ASSUME NEW w \in Writers, NEW l \in Links, Lend(w, l) PROVE [S!Next]_S!vars
  BY <1>23, RefStepLend
<1>24. ASSUME NEW w \in Writers, CoopBeginSend(w) PROVE [S!Next]_S!vars
  BY <1>24, RefStepCoopBeginSend
<1>25. ASSUME NEW w \in Writers, CoopSendAnswered(w) PROVE [S!Next]_S!vars
  BY <1>25, RefStepCoopSendAnswered
<1>26. ASSUME NEW w \in Writers, GiveBack(w) PROVE [S!Next]_S!vars
  BY <1>26, RefStepGiveBack
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6, <1>7, <1>8, <1>9, <1>10, <1>11, <1>12, <1>13, <1>14, <1>15, <1>16, <1>17, <1>18, <1>19, <1>20, <1>21, <1>22, <1>23, <1>24, <1>25, <1>26 DEF Next

THEOREM Refinement == Spec => S!Spec
<1>1. Init => S!Init
  BY InitRef
<1>2. IndInv /\ RefInv /\ [Next]_vars => [S!Next]_S!vars
  BY StepRef
<1>. QED
  BY <1>1, <1>2, SpecInv, PTL DEF Spec, S!Spec

THEOREM SpecRefines == Spec => Refines
  BY Refinement DEF Refines
====
