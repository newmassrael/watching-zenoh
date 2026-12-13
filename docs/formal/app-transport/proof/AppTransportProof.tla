---- MODULE AppTransportProof ----
(***************************************************************************)
(* TLAPS proof that IndInv of AppTransport is an inductive invariant of    *)
(* Spec, for every set of links and writers and every bound, with every    *)
(* part in and WritableMark = "flag", and that it implies the protocol's   *)
(* safety invariants. Each action's step is the THEOREM of a module of    *)
(* its own (AppTransportProofStep<Action>), checked by a tlapm run of its  *)
(* own; this module checks the rest and the case split of Next.            *)
(* Each SMT obligation is bounded by a deterministic z3 rlimit budget,     *)
(* USE SMTT("r10") below (30,000,000), never by a wall-clock timeout.      *)
(***************************************************************************)
EXTENDS AppTransportProofStepReserve, AppTransportProofStepWrite, AppTransportProofStepOpenCall,
        AppTransportProofStepOpenHeard, AppTransportProofStepSessionRead,
        AppTransportProofStepRelease, AppTransportProofStepHostTakeClose,
        AppTransportProofStepHostTakeDrained, AppTransportProofStepProgramOpenReturns,
        AppTransportProofStepProgramCloseReturns, AppTransportProofStepProgramDrainedReturns,
        AppTransportProofStepConnected, AppTransportProofStepProgramClosed,
        AppTransportProofStepWritable, AppTransportProofStepHand, AppTransportProofStepBeginSend,
        AppTransportProofStepSendAnswered, AppTransportProofStepProgramSendReturns,
        AppTransportProofStepHostCall, AppTransportProofStepAccept, AppTransportProofStepTakeAccept,
        AppTransportProofStepLend, AppTransportProofStepCoopBeginSend,
        AppTransportProofStepCoopSendAnswered, AppTransportProofStepGiveBack

USE SMTT("r10")

THEOREM InitIndInv == Init => IndInv
<1> SUFFICES ASSUME Init PROVE IndInv
  OBVIOUS
<1> USE Assumptions DEF PartsIn
<1>1. TV1
  BY DEF Init, TV1, IdleTicket, Ticket, Machine
<1>2. TV2
  BY DEF Init, TV2, IdleTicket, Ticket, Machine
<1>3. TV3
  BY DEF Init, TV3, IdleTicket, Ticket, Machine
<1>4. TV4
  BY DEF Init, TV4, IdleTicket, Ticket, Machine
<1>5. TV5
  BY DEF Init, TV5, IdleTicket, Ticket, Machine
<1>6. TV6
  BY DEF Init, TV6, IdleTicket, Ticket, Machine
<1>7. TV7
  BY DEF Init, TV7, IdleTicket, Ticket, Machine
<1>8. TV8
  BY DEF Init, TV8, IdleTicket, Ticket, Machine
<1>9. TV9
  BY DEF Init, TV9, IdleTicket, Ticket, Machine
<1>10. TV10
  BY DEF Init, TV10, IdleTicket, Ticket, Machine
<1>11. TV11
  BY DEF Init, TV11, IdleTicket, Ticket, Machine
<1>12. TV12
  BY DEF Init, TV12, IdleTicket, Ticket, Machine
<1>13. TV13
  BY DEF Init, TV13, IdleTicket, Ticket, Machine
<1>14. TV14
  BY DEF Init, TV14, IdleTicket, Ticket, Machine
<1>15. TV15
  BY DEF Init, TV15, IdleTicket, Ticket, Machine
<1>16. TV16
  BY DEF Init, TV16, IdleTicket, Ticket, Machine
<1>17. TV17
  BY DEF Init, TV17, IdleTicket, Ticket, Machine
<1>18. TV18
  BY DEF Init, TV18, IdleTicket, Ticket, Machine
<1>19. TV19
  BY DEF Init, TV19, IdleTicket, Ticket, Machine
<1>20. TV20
  BY DEF Init, TV20, IdleTicket, Ticket, Machine
<1>21. TV21
  BY DEF Init, TV21, IdleTicket, Ticket, Machine
<1>22. TV22
  BY DEF Init, TV22, IdleTicket, Ticket, Machine
<1>23. TV23
  BY DEF Init, TV23, IdleTicket, Ticket, Machine
<1>24. TV24
  BY DEF Init, TV24, IdleTicket, Ticket, Machine
<1>25. TV25
  BY DEF Init, TV25, IdleTicket, Ticket, Machine
<1>26. TV26
  BY DEF Init, TV26, IdleTicket, Ticket, Machine
<1>27. TV27
  BY DEF Init, TV27, IdleTicket, Ticket, Machine
<1>28. TV28
  BY DEF Init, TV28, IdleTicket, Ticket, Machine
<1>29. TV29
  BY DEF Init, TV29, IdleTicket, Ticket, Machine
<1>30. TV30
  BY DEF Init, TV30, IdleTicket, Ticket, Machine
<1>31. TV31
  BY DEF Init, TV31, IdleTicket, Ticket, Machine
<1>32. TV32
  BY DEF Init, TV32, IdleTicket, Ticket, Machine
<1>33. TV33
  BY DEF Init, TV33, IdleTicket, Ticket, Machine
<1>34. TV34
  BY DEF Init, TV34, IdleTicket, Ticket, Machine
<1>35. TV35
  BY DEF Init, TV35, IdleTicket, Ticket, Machine
<1>tv36. TV36
  BY DEF Init, TV36
<1>tv37. TV37
  BY DEF Init, TV37
<1>g9. G9
  BY DEF Init, G9, Lends, IdleTicket
<1>g10. G10
  BY DEF Init, G10, Lends, IdleTicket
<1>g11. G11
  BY DEF Init, G11, Lends, IdleTicket
<1>g12. G12
  BY DEF Init, G12, Lends, IdleTicket
<1>36. G1
  BY DEF Init, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>37. G2
  BY DEF Init, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>38. G3
  BY DEF Init, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>39. G4
  BY DEF Init, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>40. G5
  BY DEF Init, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>41. G6
  BY DEF Init, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>42. G7
  BY DEF Init, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>43. G8
  BY DEF Init, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>44. ASSUME NEW j \in Links PROVE LinkInv(j)
  BY DEF Init, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6, <1>7, <1>8, <1>9, <1>10, <1>11, <1>12, <1>13, <1>14, <1>15, <1>16, <1>17, <1>18, <1>19, <1>20, <1>21, <1>22, <1>23, <1>24, <1>25, <1>26, <1>27, <1>28, <1>29, <1>30, <1>31, <1>32, <1>33, <1>34, <1>35, <1>36, <1>37, <1>38, <1>39, <1>40, <1>41, <1>42, <1>43, <1>44, <1>tv36, <1>tv37, <1>g9, <1>g10, <1>g11, <1>g12 DEF IndInv, IndRest, TypeOK

THEOREM StepIndInv == IndInv /\ [Next]_vars => IndInv'
<1> SUFFICES ASSUME IndInv, [Next]_vars PROVE IndInv'
  OBVIOUS
<1>1. CASE UNCHANGED vars
  <2>1. TypeOK'
    BY <1>1 DEF IndInv, IndRest, vars, tableV, callV, hostV, sessV, progV, ghostV, inV, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37
  <2>2. G1' /\ G2' /\ G3' /\ G4' /\ G5' /\ G6' /\ G7' /\ G8' /\ G9' /\ G10' /\ G11' /\ G12'
    BY <1>1 DEF IndInv, IndRest, vars, tableV, callV, hostV, sessV, progV, ghostV, inV, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, OnLink, IdleTicket, Lends
  <2>3. \A j \in Links : LinkInv(j)'
    BY <1>1 DEF IndInv, IndRest, vars, tableV, callV, hostV, sessV, progV, ghostV, inV, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>. QED
    BY <2>1, <2>2, <2>3 DEF IndInv, IndRest
<1>2. ASSUME NEW l \in Links, Reserve(l) PROVE IndInv'
  BY <1>2, StepReserve
<1>3. ASSUME NEW l \in Links, Write(l) PROVE IndInv'
  BY <1>3, StepWrite
<1>4. ASSUME NEW l \in Links, OpenCall(l) PROVE IndInv'
  BY <1>4, StepOpenCall
<1>5. ASSUME NEW l \in Links, OpenHeard(l) PROVE IndInv'
  BY <1>5, StepOpenHeard
<1>6. ASSUME NEW l \in Links, SessionRead(l) PROVE IndInv'
  BY <1>6, StepSessionRead
<1>7. ASSUME NEW l \in Links, Release(l) PROVE IndInv'
  BY <1>7, StepRelease
<1>8. ASSUME NEW l \in Links, HostTakeClose(l) PROVE IndInv'
  BY <1>8, StepHostTakeClose
<1>9. ASSUME NEW l \in Links, HostTakeDrained(l) PROVE IndInv'
  BY <1>9, StepHostTakeDrained
<1>10. ASSUME NEW l \in Links, ProgramOpenReturns(l) PROVE IndInv'
  BY <1>10, StepProgramOpenReturns
<1>11. ASSUME NEW l \in Links, ProgramCloseReturns(l) PROVE IndInv'
  BY <1>11, StepProgramCloseReturns
<1>12. ASSUME NEW l \in Links, ProgramDrainedReturns(l) PROVE IndInv'
  BY <1>12, StepProgramDrainedReturns
<1>13. ASSUME NEW l \in Links, Connected(l) PROVE IndInv'
  BY <1>13, StepConnected
<1>14. ASSUME NEW l \in Links, ProgramClosed(l) PROVE IndInv'
  BY <1>14, StepProgramClosed
<1>15. ASSUME NEW l \in Links, Writable(l) PROVE IndInv'
  BY <1>15, StepWritable
<1>16. ASSUME NEW l \in Links, Hand(l) PROVE IndInv'
  BY <1>16, StepHand
<1>17. ASSUME NEW w \in Writers, NEW l \in Links, BeginSend(w, l) PROVE IndInv'
  BY <1>17, StepBeginSend
<1>18. ASSUME NEW w \in Writers, SendAnswered(w) PROVE IndInv'
  BY <1>18, StepSendAnswered
<1>19. ASSUME NEW w \in Writers, ProgramSendReturns(w) PROVE IndInv'
  BY <1>19, StepProgramSendReturns
<1>20. ASSUME HostCall PROVE IndInv'
  BY <1>20, StepHostCall
<1>21. ASSUME NEW l \in Links, Accept(l) PROVE IndInv'
  BY <1>21, StepAccept
<1>22. ASSUME NEW l \in Links, TakeAccept(l) PROVE IndInv'
  BY <1>22, StepTakeAccept
<1>23. ASSUME NEW w \in Writers, NEW l \in Links, Lend(w, l) PROVE IndInv'
  BY <1>23, StepLend
<1>24. ASSUME NEW w \in Writers, CoopBeginSend(w) PROVE IndInv'
  BY <1>24, StepCoopBeginSend
<1>25. ASSUME NEW w \in Writers, CoopSendAnswered(w) PROVE IndInv'
  BY <1>25, StepCoopSendAnswered
<1>26. ASSUME NEW w \in Writers, GiveBack(w) PROVE IndInv'
  BY <1>26, StepGiveBack
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6, <1>7, <1>8, <1>9, <1>10, <1>11, <1>12, <1>13, <1>14, <1>15, <1>16, <1>17, <1>18, <1>19, <1>20, <1>21, <1>22, <1>23, <1>24, <1>25, <1>26 DEF Next

THEOREM IndInvSafe == IndInv => Safety
<1> SUFFICES ASSUME IndInv PROVE Safety
  OBVIOUS
<1>1. OffsetIsTaken
  BY DEF IndInv, IndRest, OffsetIsTaken, LinkInv, L13, SendHeld, OnLink
<1>2. HandedIsGiven
  BY DEF IndInv, IndRest, HandedIsGiven, LinkInv, L35
<1>3. OneCall
  BY DEF IndInv, IndRest, OneCall, LinkInv, L2
<1>4. BlockedOwed
  BY DEF IndInv, IndRest, BlockedOwed, LinkInv, L16
<1>5. CloseOnce
  BY DEF IndInv, IndRest, CloseOnce, LinkInv, L31
<1>6. NothingOnFreed
  BY DEF IndInv, IndRest, NothingOnFreed, LinkInv, L2, L33, Busy, ProgramBusy, HostHolds, SendHeld, OnLink
<1>7. OfferFromTaken
  <2> SUFFICES ASSUME NEW w \in Writers, tk[w].ph = "out" PROVE tk[w].s = taken[tk[w].l]
    BY DEF OfferFromTaken
  <2>1. tk[w].l \in Links /\ tk[w].k = 0
    BY DEF IndInv, IndRest, G1, G5
  <2>2. LinkInv(tk[w].l)
    BY <2>1 DEF IndInv, IndRest
  <2>. QED
    BY <2>1, <2>2 DEF IndInv, TypeOK, TV20, TV22, Ticket, LinkInv, L11, L41, OnLink, Lends
<1>8. LentRowHeld
  BY DEF IndInv, IndRest, LentRowHeld, LinkInv, L43
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6, <1>7, <1>8 DEF Safety

THEOREM SpecIndInv == Spec => []IndInv
  BY InitIndInv, StepIndInv, PTL DEF Spec

====
