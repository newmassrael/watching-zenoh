---- MODULE AppTransportRefStepOpenHeard ----
(***************************************************************************)
(* OpenHeard keeps RefInv, and is a step of the promise or leaves its       *)
(* mapped state as it was.                                                 *)
(* Each SMT obligation is bounded by a deterministic z3 rlimit budget,     *)
(* USE SMTT("r10") below (30,000,000), never by a wall-clock timeout.      *)
(***************************************************************************)
EXTENDS AppTransportProofBase

USE SMTT("r10")

THEOREM RefInvStepOpenHeard == ASSUME IndInv, RefInv, NEW L \in Links, OpenHeard(L) PROVE RefInv'
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1>1. ASSUME NEW j \in Links PROVE R1(j)'
  BY DEF OpenHeard, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>2. ASSUME NEW j \in Links PROVE R2(j)'
  BY DEF OpenHeard, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>3. ASSUME NEW j \in Links PROVE R3(j)'
  BY DEF OpenHeard, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>4. ASSUME NEW j \in Links PROVE R4(j)'
  BY DEF OpenHeard, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>5. ASSUME NEW j \in Links PROVE R5(j)'
  BY DEF OpenHeard, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>6. ASSUME NEW j \in Links PROVE R6(j)'
  BY DEF OpenHeard, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6 DEF RefInv

THEOREM RefStepOpenHeard == ASSUME IndInv, RefInv, NEW L \in Links, OpenHeard(L) PROVE [S!Next]_S!vars
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1>1. CASE m[L] = "Opening" /\ openAns[L] = "up"
  <2>1. StOf(L) = "opening" /\ StOf(L)' = "up" /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
    BY <1>1 DEF OpenHeard, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>2. \A j \in Links : j # L =>
      (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>1 DEF OpenHeard, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G8, IdleTicket
  <2>3. AbsSt' = [AbsSt EXCEPT ![L] = "up"]
    BY <2>1, <2>2 DEF AbsSt
  <2>4. AbsCall' = AbsCall
    BY <2>1, <2>2 DEF AbsCall
  <2>5. AbsDrainOwed' = AbsDrainOwed
    BY <2>1, <2>2 DEF AbsDrainOwed
  <2>6. AbsCloseCalled' = AbsCloseCalled
    BY <1>1 DEF OpenHeard, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. S!Up(L)
    BY <1>1, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF OpenHeard, S!Up
  <2>. QED
    BY <2>8 DEF S!Next
<1>2. CASE m[L] = "Opening" /\ openAns[L] = "refused"
  <2>1. StOf(L) = "opening" /\ StOf(L)' = "gone" /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
    BY <1>2 DEF OpenHeard, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>2. \A j \in Links : j # L =>
      (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>2 DEF OpenHeard, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G8, IdleTicket
  <2>3. AbsSt' = [AbsSt EXCEPT ![L] = "gone"]
    BY <2>1, <2>2 DEF AbsSt
  <2>4. AbsCall' = AbsCall
    BY <2>1, <2>2 DEF AbsCall
  <2>5. AbsDrainOwed' = AbsDrainOwed
    BY <2>1, <2>2 DEF AbsDrainOwed
  <2>6. AbsCloseCalled' = AbsCloseCalled
    BY <1>2 DEF OpenHeard, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. S!Gone(L)
    BY <1>2, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF OpenHeard, S!Gone
  <2>. QED
    BY <2>8 DEF S!Next
<1>3. CASE ~(m[L] = "Opening" /\ openAns[L] \in {"up", "refused"})
  <2>1. StOf(L)' = StOf(L) /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
    BY <1>3 DEF OpenHeard, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>2. \A j \in Links : j # L =>
      (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>3 DEF OpenHeard, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G8, IdleTicket
  <2>3. AbsSt' = AbsSt
    BY <2>1, <2>2 DEF AbsSt
  <2>4. AbsCall' = AbsCall
    BY <2>1, <2>2 DEF AbsCall
  <2>5. AbsDrainOwed' = AbsDrainOwed
    BY <2>1, <2>2 DEF AbsDrainOwed
  <2>6. AbsCloseCalled' = AbsCloseCalled
    BY <1>3 DEF OpenHeard, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. UNCHANGED S!vars
    BY <1>3, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF OpenHeard, S!vars
  <2>. QED
    BY <2>8 DEF S!vars
<1>. QED
  BY <1>1, <1>2, <1>3
====
