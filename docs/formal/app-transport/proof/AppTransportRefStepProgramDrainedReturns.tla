---- MODULE AppTransportRefStepProgramDrainedReturns ----
(***************************************************************************)
(* ProgramDrainedReturns keeps RefInv, and is a step of the promise or leaves its *)
(* mapped state as it was.                                                 *)
(* Each SMT obligation is bounded by a deterministic z3 rlimit budget,     *)
(* USE SMTT("r10") below (30,000,000), never by a wall-clock timeout.      *)
(***************************************************************************)
EXTENDS AppTransportProofBase

USE SMTT("r10")

THEOREM RefInvStepProgramDrainedReturns == ASSUME IndInv, RefInv, NEW L \in Links, ProgramDrainedReturns(L) PROVE RefInv'
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1>1. ASSUME NEW j \in Links PROVE R1(j)'
  BY DEF ProgramDrainedReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>2. ASSUME NEW j \in Links PROVE R2(j)'
  BY DEF ProgramDrainedReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>3. ASSUME NEW j \in Links PROVE R3(j)'
  BY DEF ProgramDrainedReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>4. ASSUME NEW j \in Links PROVE R4(j)'
  BY DEF ProgramDrainedReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>5. ASSUME NEW j \in Links PROVE R5(j)'
  BY DEF ProgramDrainedReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>6. ASSUME NEW j \in Links PROVE R6(j)'
  BY DEF ProgramDrainedReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6 DEF RefInv

THEOREM RefStepProgramDrainedReturns == ASSUME IndInv, RefInv, NEW L \in Links, ProgramDrainedReturns(L) PROVE [S!Next]_S!vars
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1>1. CallOf(L) = "drained" /\ CallOf(L)' = "none" /\ DrainOwedOf(L)' = DrainOwedOf(L)
  /\ (StOf(L)' = StOf(L) \/ (StOf(L) = "leaving" /\ StOf(L)' = "released"))
  BY DEF ProgramDrainedReturns, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>2. \A j \in Links : j # L =>
      (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
  BY DEF ProgramDrainedReturns, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G8, IdleTicket
<1>3. AbsSt' \in S!Ended(L)
  <2>1. CASE StOf(L)' = StOf(L)
    <3>1. AbsSt' = AbsSt
      BY <2>1, <1>2 DEF AbsSt
    <3>. QED
      BY <3>1 DEF S!Ended
  <2>2. CASE StOf(L) = "leaving" /\ StOf(L)' = "released"
    <3>1. AbsSt[L] = "leaving" /\ AbsSt' = [AbsSt EXCEPT ![L] = "released"]
      BY <2>2, <1>2 DEF AbsSt
    <3>. QED
      BY <3>1 DEF S!Ended
  <2>. QED
    BY <1>1, <2>1, <2>2
<1>4. AbsCall' = [AbsCall EXCEPT ![L] = "none"]
  BY <1>1, <1>2 DEF AbsCall
<1>5. AbsDrainOwed' = AbsDrainOwed
  BY <1>1, <1>2 DEF AbsDrainOwed
<1>6. AbsCloseCalled' = AbsCloseCalled
  BY DEF ProgramDrainedReturns, AbsCloseCalled
<1>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
  /\ AbsDrainOwed[L] = DrainOwedOf(L)
  BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
<1>8. S!DrainedEnd(L)
  BY <1>1, <1>3, <1>4, <1>5, <1>6, <1>7 DEF ProgramDrainedReturns, S!DrainedEnd
<1>. QED
  BY <1>8 DEF S!Next
====
