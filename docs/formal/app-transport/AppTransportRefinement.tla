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
(* proved inductive here given IndInv. Each case shows the mapped value of *)
(* the link the action is on before and after, that every other link's     *)
(* stays, and lifts both to the four mapped functions.                     *)
(***************************************************************************)
EXTENDS AppTransportProof

THEOREM InitRefInv == Init => RefInv
  BY DEF Init, RefInv, R1, R2, R3, R4, R5, R6, OnLink, SendHeld, IdleTicket

THEOREM StepRefInv == IndInv /\ RefInv /\ [Next]_vars => RefInv'
<1> SUFFICES ASSUME IndInv, RefInv, [Next]_vars PROVE RefInv'
  OBVIOUS
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1>1. CASE UNCHANGED vars
  BY <1>1 DEF vars, tableV, callV, hostV, sessV, progV, ghostV, inV, RefInv, R1, R2, R3, R4, R5, R6, OnLink, SendHeld
<1>2. ASSUME NEW L \in Links, Reserve(L) PROVE RefInv'
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>2 DEF Reserve, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>2 DEF Reserve, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>2 DEF Reserve, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>2 DEF Reserve, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>2 DEF Reserve, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>2 DEF Reserve, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>3. ASSUME NEW L \in Links, Write(L) PROVE RefInv'
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>3 DEF Write, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>3 DEF Write, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>3 DEF Write, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>3 DEF Write, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>3 DEF Write, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>3 DEF Write, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>4. ASSUME NEW L \in Links, OpenCall(L) PROVE RefInv'
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>4 DEF OpenCall, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>4 DEF OpenCall, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>4 DEF OpenCall, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>4 DEF OpenCall, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>4 DEF OpenCall, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>4 DEF OpenCall, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>5. ASSUME NEW L \in Links, OpenHeard(L) PROVE RefInv'
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>5 DEF OpenHeard, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>5 DEF OpenHeard, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>5 DEF OpenHeard, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>5 DEF OpenHeard, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>5 DEF OpenHeard, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>5 DEF OpenHeard, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>6. ASSUME NEW L \in Links, SessionRead(L) PROVE RefInv'
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>6 DEF SessionRead, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>6 DEF SessionRead, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>6 DEF SessionRead, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>6 DEF SessionRead, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>6 DEF SessionRead, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>6 DEF SessionRead, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>7. ASSUME NEW L \in Links, Release(L) PROVE RefInv'
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>7 DEF Release, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>7 DEF Release, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>7 DEF Release, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>7 DEF Release, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>7 DEF Release, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>7 DEF Release, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>8. ASSUME NEW L \in Links, HostTakeClose(L) PROVE RefInv'
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>8 DEF HostTakeClose, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>8 DEF HostTakeClose, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>8 DEF HostTakeClose, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>8 DEF HostTakeClose, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>8 DEF HostTakeClose, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>8 DEF HostTakeClose, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>9. ASSUME NEW L \in Links, HostTakeDrained(L) PROVE RefInv'
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>9 DEF HostTakeDrained, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>9 DEF HostTakeDrained, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>9 DEF HostTakeDrained, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>9 DEF HostTakeDrained, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>9 DEF HostTakeDrained, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>9 DEF HostTakeDrained, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>10. ASSUME NEW L \in Links, ProgramOpenReturns(L) PROVE RefInv'
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>10 DEF ProgramOpenReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>10 DEF ProgramOpenReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>10 DEF ProgramOpenReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>10 DEF ProgramOpenReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>10 DEF ProgramOpenReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>10 DEF ProgramOpenReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>11. ASSUME NEW L \in Links, ProgramCloseReturns(L) PROVE RefInv'
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>11 DEF ProgramCloseReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>11 DEF ProgramCloseReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>11 DEF ProgramCloseReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>11 DEF ProgramCloseReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>11 DEF ProgramCloseReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>11 DEF ProgramCloseReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>12. ASSUME NEW L \in Links, ProgramDrainedReturns(L) PROVE RefInv'
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>12 DEF ProgramDrainedReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>12 DEF ProgramDrainedReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>12 DEF ProgramDrainedReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>12 DEF ProgramDrainedReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>12 DEF ProgramDrainedReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>12 DEF ProgramDrainedReturns, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>13. ASSUME NEW L \in Links, Connected(L) PROVE RefInv'
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>13 DEF Connected, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>13 DEF Connected, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>13 DEF Connected, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>13 DEF Connected, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>13 DEF Connected, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>13 DEF Connected, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>14. ASSUME NEW L \in Links, ProgramClosed(L) PROVE RefInv'
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>14 DEF ProgramClosed, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>14 DEF ProgramClosed, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>14 DEF ProgramClosed, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>14 DEF ProgramClosed, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>14 DEF ProgramClosed, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>14 DEF ProgramClosed, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>15. ASSUME NEW L \in Links, Writable(L) PROVE RefInv'
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>15 DEF Writable, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>15 DEF Writable, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>15 DEF Writable, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>15 DEF Writable, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>15 DEF Writable, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>15 DEF Writable, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>16. ASSUME NEW L \in Links, Hand(L) PROVE RefInv'
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>16 DEF Hand, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>16 DEF Hand, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>16 DEF Hand, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>16 DEF Hand, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>16 DEF Hand, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>16 DEF Hand, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>17. ASSUME NEW w \in Writers, NEW l \in Links, BeginSend(w, l) PROVE RefInv'
  <2> USE <1>17
  <2>0. tk[w] = IdleTicket /\ ~sending[l]
    BY DEF BeginSend, G2
  <2>p. PICK n \in 1..(wanted[l] - off[l]) :
          /\ tk' = [tk EXCEPT ![w] = [ph |-> "out", l |-> l, seen |-> writables[l], n |-> n,
                                       ans |-> "none", k |-> 0]]
          /\ offEnd' = [offEnd EXCEPT ![l] = off[l] + n]
    BY DEF BeginSend
  <2>q. \A v \in Writers : tk'[v] = IF v = w THEN [ph |-> "out", l |-> l, seen |-> writables[l],
                                                    n |-> n, ans |-> "none", k |-> 0]
                                    ELSE tk[v]
    BY <2>p DEF TypeOK, TV22
  <2>r. \A v \in Writers, i \in Links : OnLink(v, i)' <=> (IF v = w THEN i = l ELSE OnLink(v, i))
    BY <2>q DEF OnLink
  <2>s. \A i \in Links : SendHeld(i)' <=> (i = l \/ SendHeld(i))
    BY <2>r, <2>0, Assumptions DEF SendHeld, OnLink, IdleTicket
  <2>t. \A i \in Links : (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)' <=> (i = l \/ (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i))
    BY <2>q, <2>0 DEF IdleTicket
  <2>u. \A i \in Links : /\ ProgramBusy(i)' <=> (i = l \/ ProgramBusy(i))
                         /\ Busy(i)' <=> (i = l \/ Busy(i))
                         /\ HostHolds(i)' <=> HostHolds(i)
    BY <2>s, <2>t DEF BeginSend, ProgramBusy, Busy, HostHolds
  <2>v. ~SendHeld(l)
    BY <2>0 DEF LinkInv, L8
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>17, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>17, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>17, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>17, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>17, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>17, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>18. ASSUME NEW w \in Writers, ProgramSendReturns(w) PROVE RefInv'
  <2> USE <1>18
  <2> DEFINE t == tk[w]
              ll == t.l
  <2>0. t.ph = "out" /\ ll \in Links /\ OnLink(w, ll) /\ t.ans = "none" /\ t.k = 0 /\ t.n >= 1
    BY DEF ProgramSendReturns, G1, G5, OnLink
  <2>q. /\ \A v \in Writers \ {w} : tk'[v] = tk[v]
        /\ tk'[w].ph = "back" /\ tk'[w].l = ll /\ tk'[w].n = t.n /\ tk'[w].seen = t.seen
        /\ tk' \in [Writers -> Ticket]
    BY DEF ProgramSendReturns, TypeOK, TV22, Ticket, Answers
  <2>r. \A v \in Writers, i \in Links : OnLink(v, i)' <=> OnLink(v, i)
    BY <2>q, <2>0 DEF OnLink
  <2>s. \A i \in Links : SendHeld(i)' <=> SendHeld(i)
    BY <2>r DEF SendHeld
  <2>t. \A i \in Links : (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)' <=> (i # ll /\ (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i))
    BY <2>q, <2>0 DEF G3, OnLink
  <2>u. \A i \in Links : /\ ProgramBusy(i)' <=> (i # ll /\ ProgramBusy(i))
                         /\ Busy(i)' <=> Busy(i)
                         /\ HostHolds(i)' <=> HostHolds(i)
    BY <2>s, <2>t, <2>0 DEF ProgramSendReturns, ProgramBusy, Busy, HostHolds, LinkInv, L3, L5, SendHeld
  <2>v. SendHeld(ll) /\ ~HostHolds(ll) /\ ~closeOut[ll] /\ ~drainOut[ll] /\ ~openOut[ll]
        /\ calls[ll] = 1
    BY <2>0 DEF SendHeld, LinkInv, L2, L3, L5, ProgramBusy
  <2>w. \/ \E k \in 1..t.n : /\ tk'[w].ans = "took" /\ tk'[w].k = k
                             /\ taken' = [taken EXCEPT ![ll] = @ + k]
                             /\ owesWritable' = owesWritable
        \/ /\ tk'[w].ans = "block" /\ tk'[w].k = 0 /\ taken' = taken
           /\ owesWritable' = [owesWritable EXCEPT ![ll] = TRUE]
        \/ /\ tk'[w].ans \in {"closed", "failed"} /\ tk'[w].k = 0 /\ taken' = taken
           /\ owesWritable' = owesWritable
    BY <2>0 DEF ProgramSendReturns, TypeOK, TV22, Ticket
  <2>b. PICK L \in Links : L = ll
    BY <2>0
  <2>d. (\E k \in 1..tk[w].n : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "took", !.k = k]] /\ taken' = [taken EXCEPT ![L] = @ + k] /\ fatal' = (IF L \in Datagram /\ k < tk[w].n THEN [fatal EXCEPT ![L] = TRUE] ELSE fatal) /\ UNCHANGED <<blocks, owesWritable, blockedAns>>) \/ (blocks[L] < MaxBlocks /\ tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "block"]] /\ blocks' = [blocks EXCEPT ![L] = @ + 1] /\ owesWritable' = [owesWritable EXCEPT ![L] = TRUE] /\ blockedAns' = [blockedAns EXCEPT ![L] = TRUE] /\ UNCHANGED <<taken, fatal>>) \/ (\E a \in {"closed", "failed"} : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = a]] /\ fatal' = [fatal EXCEPT ![L] = TRUE] /\ UNCHANGED <<taken, blocks, owesWritable, blockedAns>>)
    BY <2>b DEF ProgramSendReturns
  <2>e. tk[w] \in Ticket /\ ~blockedAns[L] /\ ~(fatal[L] /\ m[L] \in {"Open", "Blocked"})
    BY <2>b, <2>0 DEF TV22, RefInv, R4, R6, LinkInv, L16, OnLink
  <2>1. CASE (\E k \in 1..tk[w].n : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "took", !.k = k]] /\ taken' = [taken EXCEPT ![L] = @ + k] /\ fatal' = (IF L \in Datagram /\ k < tk[w].n THEN [fatal EXCEPT ![L] = TRUE] ELSE fatal) /\ UNCHANGED <<blocks, owesWritable, blockedAns>>)
    <3>1. ASSUME NEW j \in Links PROVE R1(j)'
      BY <1>18, <2>b, <2>e, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>1 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. ASSUME NEW j \in Links PROVE R2(j)'
      BY <1>18, <2>b, <2>e, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>1 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. ASSUME NEW j \in Links PROVE R3(j)'
      BY <1>18, <2>b, <2>e, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>1 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. ASSUME NEW j \in Links PROVE R4(j)'
      <4> SUFFICES ASSUME NEW v \in Writers, OnLink(v, j)',
                          ~(tk'[v].ph = "back" /\ tk'[v].ans = "block")
                   PROVE ~blockedAns'[j]
        BY DEF R4
      <4>1. CASE v = w
        <5>1. j = L /\ tk'[w] = [tk[w] EXCEPT !.ph = tk'[w].ph, !.ans = tk'[w].ans, !.k = tk'[w].k]
          BY <4>1, <2>0, <2>b, <2>e, <2>q, <2>r DEF OnLink, Ticket, TV22
        <5>2. tk'[w].ph = "back"
          BY <2>q
        <5>. QED
          BY <5>1, <5>2, <4>1, <2>1, <2>e DEF Ticket, TV28
      <4>2. CASE v # w
        <5>1. tk'[v] = tk[v] /\ OnLink(v, j)
          BY <4>2, <2>0, <2>b, <2>e, <2>q, <2>r DEF OnLink
        <5>2. j # L
          BY <5>1, <4>2, <2>0, <2>b DEF G3, OnLink
        <5>3. blockedAns'[j] = blockedAns[j]
          BY <5>2, <2>1 DEF TV28
        <5>. QED
          BY <5>1, <5>3, <4>2 DEF RefInv, R4
      <4>. QED
        BY <4>1, <4>2
    <3>5. ASSUME NEW j \in Links PROVE R5(j)'
      BY <1>18, <2>b, <2>e, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>1 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. ASSUME NEW j \in Links PROVE R6(j)'
      <4> SUFFICES ASSUME NEW v \in Writers, OnLink(v, j)', fatal'[j], m'[j] \in {"Open", "Blocked"}
                   PROVE /\ tk'[v].ph = "back"
                         /\ \/ tk'[v].ans \in {"closed", "failed"}
                            \/ tk'[v].ans = "took" /\ j \in Datagram /\ tk'[v].k < tk'[v].n
        BY DEF R6
      <4>0. m' = m
        BY DEF ProgramSendReturns
      <4>1. CASE v = w
        <5>1. j = L
          BY <4>1, <2>0, <2>b, <2>e, <2>q, <2>r DEF OnLink
        <5>2. ~fatal[L]
          BY <5>1, <4>0, <2>e
        <5>. QED
          <6>1. PICK k \in 1..tk[w].n : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "took", !.k = k]] /\ fatal' = (IF L \in Datagram /\ k < tk[w].n THEN [fatal EXCEPT ![L] = TRUE] ELSE fatal)
            BY <2>1
          <6>2. tk'[w].ans = "took" /\ tk'[w].k = k /\ tk'[w].n = tk[w].n /\ tk'[w].ph = "back"
            BY <6>1, <2>e DEF TV22, Ticket
          <6>3. L \in Datagram /\ k < tk[w].n
            BY <6>1, <5>1, <5>2 DEF TV30
          <6>. QED
            BY <6>2, <6>3, <5>1, <4>1
      <4>2. CASE v # w
        <5>1. tk'[v] = tk[v] /\ OnLink(v, j)
          BY <4>2, <2>0, <2>b, <2>e, <2>q, <2>r DEF OnLink
        <5>2. j # L
          BY <5>1, <4>2, <2>0, <2>b DEF G3, OnLink
        <5>3. fatal'[j] = fatal[j]
          BY <5>2, <2>1 DEF TV30
        <5>. QED
          BY <5>1, <5>3, <4>0, <4>2 DEF RefInv, R6
      <4>. QED
        BY <4>1, <4>2
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6 DEF RefInv
  <2>2. CASE (blocks[L] < MaxBlocks /\ tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "block"]] /\ blocks' = [blocks EXCEPT ![L] = @ + 1] /\ owesWritable' = [owesWritable EXCEPT ![L] = TRUE] /\ blockedAns' = [blockedAns EXCEPT ![L] = TRUE] /\ UNCHANGED <<taken, fatal>>)
    <3>1. ASSUME NEW j \in Links PROVE R1(j)'
      BY <1>18, <2>b, <2>e, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>2 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. ASSUME NEW j \in Links PROVE R2(j)'
      BY <1>18, <2>b, <2>e, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>2 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. ASSUME NEW j \in Links PROVE R3(j)'
      BY <1>18, <2>b, <2>e, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>2 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. ASSUME NEW j \in Links PROVE R4(j)'
      <4> SUFFICES ASSUME NEW v \in Writers, OnLink(v, j)',
                          ~(tk'[v].ph = "back" /\ tk'[v].ans = "block")
                   PROVE ~blockedAns'[j]
        BY DEF R4
      <4>1. CASE v = w
        <5>1. j = L /\ tk'[w] = [tk[w] EXCEPT !.ph = tk'[w].ph, !.ans = tk'[w].ans, !.k = tk'[w].k]
          BY <4>1, <2>0, <2>b, <2>e, <2>q, <2>r DEF OnLink, Ticket, TV22
        <5>2. tk'[w].ph = "back"
          BY <2>q
        <5>. QED
          <6>1. tk'[w].ans = "block"
            BY <2>2, <2>e DEF TV22, Ticket
          <6>. QED
            BY <6>1, <5>1, <5>2, <4>1
      <4>2. CASE v # w
        <5>1. tk'[v] = tk[v] /\ OnLink(v, j)
          BY <4>2, <2>0, <2>b, <2>e, <2>q, <2>r DEF OnLink
        <5>2. j # L
          BY <5>1, <4>2, <2>0, <2>b DEF G3, OnLink
        <5>3. blockedAns'[j] = blockedAns[j]
          BY <5>2, <2>2 DEF TV28
        <5>. QED
          BY <5>1, <5>3, <4>2 DEF RefInv, R4
      <4>. QED
        BY <4>1, <4>2
    <3>5. ASSUME NEW j \in Links PROVE R5(j)'
      BY <1>18, <2>b, <2>e, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>2 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. ASSUME NEW j \in Links PROVE R6(j)'
      <4> SUFFICES ASSUME NEW v \in Writers, OnLink(v, j)', fatal'[j], m'[j] \in {"Open", "Blocked"}
                   PROVE /\ tk'[v].ph = "back"
                         /\ \/ tk'[v].ans \in {"closed", "failed"}
                            \/ tk'[v].ans = "took" /\ j \in Datagram /\ tk'[v].k < tk'[v].n
        BY DEF R6
      <4>0. m' = m
        BY DEF ProgramSendReturns
      <4>1. CASE v = w
        <5>1. j = L
          BY <4>1, <2>0, <2>b, <2>e, <2>q, <2>r DEF OnLink
        <5>2. ~fatal[L]
          BY <5>1, <4>0, <2>e
        <5>. QED
          BY <5>1, <5>2, <4>1, <2>2, <2>e DEF Ticket, TV30
      <4>2. CASE v # w
        <5>1. tk'[v] = tk[v] /\ OnLink(v, j)
          BY <4>2, <2>0, <2>b, <2>e, <2>q, <2>r DEF OnLink
        <5>2. j # L
          BY <5>1, <4>2, <2>0, <2>b DEF G3, OnLink
        <5>3. fatal'[j] = fatal[j]
          BY <5>2, <2>2 DEF TV30
        <5>. QED
          BY <5>1, <5>3, <4>0, <4>2 DEF RefInv, R6
      <4>. QED
        BY <4>1, <4>2
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6 DEF RefInv
  <2>3. CASE (\E a \in {"closed", "failed"} : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = a]] /\ fatal' = [fatal EXCEPT ![L] = TRUE] /\ UNCHANGED <<taken, blocks, owesWritable, blockedAns>>)
    <3>1. ASSUME NEW j \in Links PROVE R1(j)'
      BY <1>18, <2>b, <2>e, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>3 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. ASSUME NEW j \in Links PROVE R2(j)'
      BY <1>18, <2>b, <2>e, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>3 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. ASSUME NEW j \in Links PROVE R3(j)'
      BY <1>18, <2>b, <2>e, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>3 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. ASSUME NEW j \in Links PROVE R4(j)'
      <4> SUFFICES ASSUME NEW v \in Writers, OnLink(v, j)',
                          ~(tk'[v].ph = "back" /\ tk'[v].ans = "block")
                   PROVE ~blockedAns'[j]
        BY DEF R4
      <4>1. CASE v = w
        <5>1. j = L /\ tk'[w] = [tk[w] EXCEPT !.ph = tk'[w].ph, !.ans = tk'[w].ans, !.k = tk'[w].k]
          BY <4>1, <2>0, <2>b, <2>e, <2>q, <2>r DEF OnLink, Ticket, TV22
        <5>2. tk'[w].ph = "back"
          BY <2>q
        <5>. QED
          BY <5>1, <5>2, <4>1, <2>3, <2>e DEF Ticket, TV28
      <4>2. CASE v # w
        <5>1. tk'[v] = tk[v] /\ OnLink(v, j)
          BY <4>2, <2>0, <2>b, <2>e, <2>q, <2>r DEF OnLink
        <5>2. j # L
          BY <5>1, <4>2, <2>0, <2>b DEF G3, OnLink
        <5>3. blockedAns'[j] = blockedAns[j]
          BY <5>2, <2>3 DEF TV28
        <5>. QED
          BY <5>1, <5>3, <4>2 DEF RefInv, R4
      <4>. QED
        BY <4>1, <4>2
    <3>5. ASSUME NEW j \in Links PROVE R5(j)'
      BY <1>18, <2>b, <2>e, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>3 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. ASSUME NEW j \in Links PROVE R6(j)'
      <4> SUFFICES ASSUME NEW v \in Writers, OnLink(v, j)', fatal'[j], m'[j] \in {"Open", "Blocked"}
                   PROVE /\ tk'[v].ph = "back"
                         /\ \/ tk'[v].ans \in {"closed", "failed"}
                            \/ tk'[v].ans = "took" /\ j \in Datagram /\ tk'[v].k < tk'[v].n
        BY DEF R6
      <4>0. m' = m
        BY DEF ProgramSendReturns
      <4>1. CASE v = w
        <5>1. j = L
          BY <4>1, <2>0, <2>b, <2>e, <2>q, <2>r DEF OnLink
        <5>2. ~fatal[L]
          BY <5>1, <4>0, <2>e
        <5>. QED
          <6>1. PICK a \in {"closed", "failed"} : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = a]]
            BY <2>3
          <6>2. tk'[w].ans = a /\ tk'[w].ph = "back"
            BY <6>1, <2>e DEF TV22, Ticket
          <6>. QED
            BY <6>2, <5>1, <4>1
      <4>2. CASE v # w
        <5>1. tk'[v] = tk[v] /\ OnLink(v, j)
          BY <4>2, <2>0, <2>b, <2>e, <2>q, <2>r DEF OnLink
        <5>2. j # L
          BY <5>1, <4>2, <2>0, <2>b DEF G3, OnLink
        <5>3. fatal'[j] = fatal[j]
          BY <5>2, <2>3 DEF TV30
        <5>. QED
          BY <5>1, <5>3, <4>0, <4>2 DEF RefInv, R6
      <4>. QED
        BY <4>1, <4>2
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6 DEF RefInv
  <2>. QED
    BY <2>d, <2>1, <2>2, <2>3
<1>19. ASSUME NEW w \in Writers, SendAnswered(w) PROVE RefInv'
  <2> USE <1>19
  <2> DEFINE t == tk[w]
              ll == t.l
  <2>0. t.ph = "back" /\ ll \in Links /\ OnLink(w, ll) /\ t.ans # "none"
    BY DEF SendAnswered, G1, G4, OnLink
  <2>p. tk' = [tk EXCEPT ![w] = IdleTicket]
    BY DEF SendAnswered
  <2>q. \A v \in Writers : tk'[v] = IF v = w THEN IdleTicket ELSE tk[v]
    BY <2>p DEF TypeOK, TV22
  <2>r. \A v \in Writers, i \in Links : OnLink(v, i)' <=> (v # w /\ OnLink(v, i))
    BY <2>q, Assumptions DEF OnLink, IdleTicket
  <2>s. \A i \in Links : SendHeld(i)' <=> (i # ll /\ SendHeld(i))
    <3>1. \A v \in Writers : OnLink(v, ll) => v = w
      BY <2>0 DEF G3
    <3>2. \A i \in Links : (\E v \in Writers : v # w /\ OnLink(v, i))
                              <=> (i # ll /\ \E v \in Writers : OnLink(v, i))
      BY <3>1, <2>0 DEF OnLink
    <3>. QED
      BY <2>r, <3>2 DEF SendHeld
  <2>t. \A i \in Links : (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)' <=> (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)
    BY <2>q, <2>0 DEF IdleTicket
  <2>u. \A i \in Links : /\ ProgramBusy(i)' <=> ProgramBusy(i)
                         /\ Busy(i)' <=> (IF i = ll THEN openOut[i] \/ openAns[i] # "none"
                                                         \/ HostHolds(i) \/ closeOut[i] \/ drainOut[i]
                                          ELSE Busy(i))
                         /\ HostHolds(i)' <=> HostHolds(i)
    BY <2>s, <2>t DEF SendAnswered, ProgramBusy, Busy, HostHolds
  <2>v. SendHeld(ll) /\ ~HostHolds(ll) /\ ~closeOut[ll] /\ ~drainOut[ll] /\ openAns[ll] = "none"
        /\ ~openOut[ll] /\ sending[ll] /\ tcalls[ll] = 1
    BY <2>0 DEF SendHeld, LinkInv, L1, L3, L4, L5, L8, Busy
  <2>b. PICK L \in Links : L = ll
    BY <2>0
  <2>e. /\ tk[w] \in Ticket /\ m[L] # "Blocked" /\ sinceBegin[L] = writableSince[L]
        /\ (tk[w].ans # "block" => ~blockedAns[L])
        /\ (fatal[L] /\ m[L] = "Open" => (tk[w].ans \in {"closed", "failed"} \/ (tk[w].ans = "took" /\ L \in Datagram /\ tk[w].k < tk[w].n)))
        /\ (m[L] = "Open" => ~freed[L])
    BY <2>b, <2>0, <2>v DEF TV22, RefInv, R3, R4, R6, LinkInv, L16, L33, OnLink, SendHeld, Machine
  <2>f. \A j \in Links : j # L => m'[j] = m[j]
    BY <2>b DEF SendAnswered, TV1
  <2>1. CASE m[L] = "Open" /\ (tk[w].ans \in {"closed", "failed"} \/ (tk[w].ans = "took" /\ L \in Datagram /\ tk[w].k < tk[w].n))
    <3>0. m'[L] = "Closed"
      BY <2>b, <2>e, <2>1 DEF SendAnswered, TV1
    <3>1. ASSUME NEW j \in Links PROVE R1(j)'
      BY <1>19, <2>b, <2>e, <2>f, <3>0, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>1 DEF SendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. ASSUME NEW j \in Links PROVE R2(j)'
      <4> SUFFICES ASSUME fatal'[j], m'[j] \in {"Open", "Blocked"} PROVE SendHeld(j)'
        BY DEF R2
      <4>0. fatal' = fatal
        BY DEF SendAnswered
      <4>1. CASE j = L
        <5>1. ~(fatal[L] /\ m'[L] \in {"Open", "Blocked"})
          BY <2>1, <3>0, <2>e
        <5>. QED
          BY <5>1, <4>0, <4>1
      <4>2. CASE j # L
        <5>1. m'[j] = m[j] /\ (SendHeld(j)' <=> SendHeld(j))
          BY <4>2, <2>f, <2>s, <2>b
        <5>. QED
          BY <5>1, <4>0 DEF RefInv, R2
      <4>. QED
        BY <4>1, <4>2
    <3>3. ASSUME NEW j \in Links PROVE R3(j)'
      BY <1>19, <2>b, <2>e, <2>f, <3>0, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>1 DEF SendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. ASSUME NEW j \in Links PROVE R4(j)'
      BY <1>19, <2>b, <2>e, <2>f, <3>0, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>1 DEF SendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. ASSUME NEW j \in Links PROVE R5(j)'
      <4> SUFFICES ASSUME m'[j] = "Open", ~SendHeld(j)', blockedAns'[j] PROVE writableSince'[j]
        BY DEF R5
      <4>0. blockedAns' = blockedAns /\ writableSince' = writableSince
        BY DEF SendAnswered
      <4>1. CASE j = L
        <5>1. m[L] = "Open" /\ (tk[w].ans # "block" \/ sinceBegin[L])
          BY <4>1, <2>1, <3>0
        <5>. QED
          BY <5>1, <4>0, <4>1, <2>e
      <4>2. CASE j # L
        <5>1. m'[j] = m[j] /\ (SendHeld(j)' <=> SendHeld(j))
          BY <4>2, <2>f, <2>s, <2>b
        <5>. QED
          BY <5>1, <4>0 DEF RefInv, R5
      <4>. QED
        BY <4>1, <4>2
    <3>6. ASSUME NEW j \in Links PROVE R6(j)'
      BY <1>19, <2>b, <2>e, <2>f, <3>0, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>1 DEF SendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6 DEF RefInv
  <2>2. CASE m[L] = "Open" /\ tk[w].ans = "block" /\ ~sinceBegin[L]
    <3>0. m'[L] = "Blocked"
      BY <2>b, <2>e, <2>2 DEF SendAnswered, TV1, SawNewWritable
    <3>1. ASSUME NEW j \in Links PROVE R1(j)'
      BY <1>19, <2>b, <2>e, <2>f, <3>0, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>2 DEF SendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. ASSUME NEW j \in Links PROVE R2(j)'
      <4> SUFFICES ASSUME fatal'[j], m'[j] \in {"Open", "Blocked"} PROVE SendHeld(j)'
        BY DEF R2
      <4>0. fatal' = fatal
        BY DEF SendAnswered
      <4>1. CASE j = L
        <5>1. ~(fatal[L] /\ m'[L] \in {"Open", "Blocked"})
          BY <2>2, <3>0, <2>e
        <5>. QED
          BY <5>1, <4>0, <4>1
      <4>2. CASE j # L
        <5>1. m'[j] = m[j] /\ (SendHeld(j)' <=> SendHeld(j))
          BY <4>2, <2>f, <2>s, <2>b
        <5>. QED
          BY <5>1, <4>0 DEF RefInv, R2
      <4>. QED
        BY <4>1, <4>2
    <3>3. ASSUME NEW j \in Links PROVE R3(j)'
      BY <1>19, <2>b, <2>e, <2>f, <3>0, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>2 DEF SendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. ASSUME NEW j \in Links PROVE R4(j)'
      BY <1>19, <2>b, <2>e, <2>f, <3>0, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>2 DEF SendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. ASSUME NEW j \in Links PROVE R5(j)'
      <4> SUFFICES ASSUME m'[j] = "Open", ~SendHeld(j)', blockedAns'[j] PROVE writableSince'[j]
        BY DEF R5
      <4>0. blockedAns' = blockedAns /\ writableSince' = writableSince
        BY DEF SendAnswered
      <4>1. CASE j = L
        <5>1. m[L] = "Open" /\ (tk[w].ans # "block" \/ sinceBegin[L])
          BY <4>1, <2>2, <3>0
        <5>. QED
          BY <5>1, <4>0, <4>1, <2>e
      <4>2. CASE j # L
        <5>1. m'[j] = m[j] /\ (SendHeld(j)' <=> SendHeld(j))
          BY <4>2, <2>f, <2>s, <2>b
        <5>. QED
          BY <5>1, <4>0 DEF RefInv, R5
      <4>. QED
        BY <4>1, <4>2
    <3>6. ASSUME NEW j \in Links PROVE R6(j)'
      BY <1>19, <2>b, <2>e, <2>f, <3>0, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>2 DEF SendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6 DEF RefInv
  <2>3. CASE ~(m[L] = "Open" /\ (tk[w].ans \in {"closed", "failed"} \/ (tk[w].ans = "took" /\ L \in Datagram /\ tk[w].k < tk[w].n))) /\ ~(m[L] = "Open" /\ tk[w].ans = "block" /\ ~sinceBegin[L])
    <3>0. m'[L] = m[L]
      BY <2>b, <2>e, <2>3 DEF SendAnswered, TV1, SawNewWritable
    <3>1. ASSUME NEW j \in Links PROVE R1(j)'
      BY <1>19, <2>b, <2>e, <2>f, <3>0, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>3 DEF SendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. ASSUME NEW j \in Links PROVE R2(j)'
      <4> SUFFICES ASSUME fatal'[j], m'[j] \in {"Open", "Blocked"} PROVE SendHeld(j)'
        BY DEF R2
      <4>0. fatal' = fatal
        BY DEF SendAnswered
      <4>1. CASE j = L
        <5>1. ~(fatal[L] /\ m'[L] \in {"Open", "Blocked"})
          BY <2>3, <3>0, <2>e
        <5>. QED
          BY <5>1, <4>0, <4>1
      <4>2. CASE j # L
        <5>1. m'[j] = m[j] /\ (SendHeld(j)' <=> SendHeld(j))
          BY <4>2, <2>f, <2>s, <2>b
        <5>. QED
          BY <5>1, <4>0 DEF RefInv, R2
      <4>. QED
        BY <4>1, <4>2
    <3>3. ASSUME NEW j \in Links PROVE R3(j)'
      BY <1>19, <2>b, <2>e, <2>f, <3>0, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>3 DEF SendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. ASSUME NEW j \in Links PROVE R4(j)'
      BY <1>19, <2>b, <2>e, <2>f, <3>0, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>3 DEF SendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. ASSUME NEW j \in Links PROVE R5(j)'
      <4> SUFFICES ASSUME m'[j] = "Open", ~SendHeld(j)', blockedAns'[j] PROVE writableSince'[j]
        BY DEF R5
      <4>0. blockedAns' = blockedAns /\ writableSince' = writableSince
        BY DEF SendAnswered
      <4>1. CASE j = L
        <5>1. m[L] = "Open" /\ (tk[w].ans # "block" \/ sinceBegin[L])
          BY <4>1, <2>3, <3>0
        <5>. QED
          BY <5>1, <4>0, <4>1, <2>e
      <4>2. CASE j # L
        <5>1. m'[j] = m[j] /\ (SendHeld(j)' <=> SendHeld(j))
          BY <4>2, <2>f, <2>s, <2>b
        <5>. QED
          BY <5>1, <4>0 DEF RefInv, R5
      <4>. QED
        BY <4>1, <4>2
    <3>6. ASSUME NEW j \in Links PROVE R6(j)'
      BY <1>19, <2>b, <2>e, <2>f, <3>0, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>3 DEF SendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6 DEF RefInv
  <2>. QED
    BY <2>1, <2>2, <2>3
<1>20. ASSUME HostCall PROVE RefInv'
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>20 DEF HostCall, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>20 DEF HostCall, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>20 DEF HostCall, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>20 DEF HostCall, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>20 DEF HostCall, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>20 DEF HostCall, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6, <1>7, <1>8, <1>9, <1>10, <1>11, <1>12, <1>13, <1>14, <1>15, <1>16, <1>17, <1>18, <1>19, <1>20 DEF Next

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
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1>1. CASE UNCHANGED vars
  BY <1>1 DEF vars, tableV, callV, hostV, sessV, progV, ghostV, inV, S!vars, AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed, StOf, CallOf, DrainOwedOf
<1>2. ASSUME NEW L \in Links, Reserve(L) PROVE [S!Next]_S!vars
  <2>1. StOf(L) = "none" /\ StOf(L)' = "opening" /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
    BY <1>2 DEF Reserve, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>2 DEF Reserve, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
  <2>3. AbsSt' = [AbsSt EXCEPT ![L] = "opening"]
    BY <2>1, <2>2 DEF AbsSt
  <2>4. AbsCall' = AbsCall
    BY <2>1, <2>2 DEF AbsCall
  <2>5. AbsDrainOwed' = AbsDrainOwed
    BY <2>1, <2>2 DEF AbsDrainOwed
  <2>6. AbsCloseCalled' = AbsCloseCalled
    BY <1>2 DEF Reserve, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. S!Reserve(L)
    BY <1>2, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF Reserve, S!Reserve
  <2>. QED
    BY <2>8 DEF S!Next
<1>3. ASSUME NEW L \in Links, Write(L) PROVE [S!Next]_S!vars
  <2>1. StOf(L) \notin {"none", "released"} /\ StOf(L)' = StOf(L) /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
    BY <1>3 DEF Write, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>3 DEF Write, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
  <2>3. AbsSt' = AbsSt
    BY <2>1, <2>2 DEF AbsSt
  <2>4. AbsCall' = AbsCall
    BY <2>1, <2>2 DEF AbsCall
  <2>5. AbsDrainOwed' = AbsDrainOwed
    BY <2>1, <2>2 DEF AbsDrainOwed
  <2>6. AbsCloseCalled' = AbsCloseCalled
    BY <1>3 DEF Write, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. S!Write(L)
    BY <1>3, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF Write, S!Write, S!Held
  <2>. QED
    BY <2>8 DEF S!Next
<1>4. ASSUME NEW L \in Links, OpenCall(L) PROVE [S!Next]_S!vars
  <2>1. StOf(L) = "opening" /\ CallOf(L) = "none" /\ StOf(L)' = StOf(L) /\ CallOf(L)' = "open"
    /\ DrainOwedOf(L)' = DrainOwedOf(L)
    BY <1>4 DEF OpenCall, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>4 DEF OpenCall, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
  <2>3. AbsSt' = AbsSt
    BY <2>1, <2>2 DEF AbsSt
  <2>4. AbsCall' = [AbsCall EXCEPT ![L] = "open"]
    BY <2>1, <2>2 DEF AbsCall
  <2>5. AbsDrainOwed' = AbsDrainOwed
    BY <2>1, <2>2 DEF AbsDrainOwed
  <2>6. AbsCloseCalled' = AbsCloseCalled
    BY <1>4 DEF OpenCall, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. S!OpenBegin(L)
    BY <1>4, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF OpenCall, S!OpenBegin
  <2>. QED
    BY <2>8 DEF S!Next
<1>5. ASSUME NEW L \in Links, OpenHeard(L) PROVE [S!Next]_S!vars
  <2>1. CASE m[L] = "Opening" /\ openAns[L] = "up"
    <3>1. StOf(L) = "opening" /\ StOf(L)' = "up" /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
      BY <1>5, <2>1 DEF OpenHeard, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
      BY <1>5, <2>1 DEF OpenHeard, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
    <3>3. AbsSt' = [AbsSt EXCEPT ![L] = "up"]
      BY <3>1, <3>2 DEF AbsSt
    <3>4. AbsCall' = AbsCall
      BY <3>1, <3>2 DEF AbsCall
    <3>5. AbsDrainOwed' = AbsDrainOwed
      BY <3>1, <3>2 DEF AbsDrainOwed
    <3>6. AbsCloseCalled' = AbsCloseCalled
      BY <1>5, <2>1 DEF OpenHeard, AbsCloseCalled
    <3>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
      /\ AbsDrainOwed[L] = DrainOwedOf(L)
      BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
    <3>8. S!Up(L)
      BY <1>5, <2>1, <3>1, <3>3, <3>4, <3>5, <3>6, <3>7 DEF OpenHeard, S!Up
    <3>. QED
      BY <3>8 DEF S!Next
  <2>2. CASE m[L] = "Opening" /\ openAns[L] = "refused"
    <3>1. StOf(L) = "opening" /\ StOf(L)' = "gone" /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
      BY <1>5, <2>2 DEF OpenHeard, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
      BY <1>5, <2>2 DEF OpenHeard, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
    <3>3. AbsSt' = [AbsSt EXCEPT ![L] = "gone"]
      BY <3>1, <3>2 DEF AbsSt
    <3>4. AbsCall' = AbsCall
      BY <3>1, <3>2 DEF AbsCall
    <3>5. AbsDrainOwed' = AbsDrainOwed
      BY <3>1, <3>2 DEF AbsDrainOwed
    <3>6. AbsCloseCalled' = AbsCloseCalled
      BY <1>5, <2>2 DEF OpenHeard, AbsCloseCalled
    <3>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
      /\ AbsDrainOwed[L] = DrainOwedOf(L)
      BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
    <3>8. S!Gone(L)
      BY <1>5, <2>2, <3>1, <3>3, <3>4, <3>5, <3>6, <3>7 DEF OpenHeard, S!Gone
    <3>. QED
      BY <3>8 DEF S!Next
  <2>3. CASE ~(m[L] = "Opening" /\ openAns[L] \in {"up", "refused"})
    <3>1. StOf(L)' = StOf(L) /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
      BY <1>5, <2>3 DEF OpenHeard, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
      BY <1>5, <2>3 DEF OpenHeard, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
    <3>3. AbsSt' = AbsSt
      BY <3>1, <3>2 DEF AbsSt
    <3>4. AbsCall' = AbsCall
      BY <3>1, <3>2 DEF AbsCall
    <3>5. AbsDrainOwed' = AbsDrainOwed
      BY <3>1, <3>2 DEF AbsDrainOwed
    <3>6. AbsCloseCalled' = AbsCloseCalled
      BY <1>5, <2>3 DEF OpenHeard, AbsCloseCalled
    <3>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
      /\ AbsDrainOwed[L] = DrainOwedOf(L)
      BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
    <3>8. UNCHANGED S!vars
      BY <1>5, <2>3, <3>1, <3>3, <3>4, <3>5, <3>6, <3>7 DEF OpenHeard, S!vars
    <3>. QED
      BY <3>8 DEF S!vars
  <2>. QED
    BY <2>1, <2>2, <2>3
<1>6. ASSUME NEW L \in Links, SessionRead(L) PROVE [S!Next]_S!vars
  <2>1. CASE refusedFull[L] /\ 2 * (handed[L] - (read[L] + 1)) <= Queue
    <3>1. StOf(L) \notin {"none", "released"} /\ StOf(L)' = StOf(L) /\ CallOf(L)' = CallOf(L)
      /\ DrainOwedOf(L)' = TRUE
      BY <1>6, <2>1 DEF SessionRead, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
      BY <1>6, <2>1 DEF SessionRead, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
    <3>3. AbsSt' = AbsSt
      BY <3>1, <3>2 DEF AbsSt
    <3>4. AbsCall' = AbsCall
      BY <3>1, <3>2 DEF AbsCall
    <3>5. AbsDrainOwed' = [AbsDrainOwed EXCEPT ![L] = TRUE]
      BY <3>1, <3>2 DEF AbsDrainOwed
    <3>6. AbsCloseCalled' = AbsCloseCalled
      BY <1>6, <2>1 DEF SessionRead, AbsCloseCalled
    <3>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
      /\ AbsDrainOwed[L] = DrainOwedOf(L)
      BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
    <3>8. S!Read(L)
      BY <1>6, <2>1, <3>1, <3>3, <3>4, <3>5, <3>6, <3>7, <2>1 DEF SessionRead, S!Read, S!Held
    <3>. QED
      BY <3>8 DEF S!Next
  <2>2. CASE ~(refusedFull[L] /\ 2 * (handed[L] - (read[L] + 1)) <= Queue)
    <3>1. StOf(L) \notin {"none", "released"} /\ StOf(L)' = StOf(L) /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
      BY <1>6, <2>2 DEF SessionRead, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
      BY <1>6, <2>2 DEF SessionRead, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
    <3>3. AbsSt' = AbsSt
      BY <3>1, <3>2 DEF AbsSt
    <3>4. AbsCall' = AbsCall
      BY <3>1, <3>2 DEF AbsCall
    <3>5. AbsDrainOwed' = AbsDrainOwed
      BY <3>1, <3>2 DEF AbsDrainOwed
    <3>6. AbsCloseCalled' = AbsCloseCalled
      BY <1>6, <2>2 DEF SessionRead, AbsCloseCalled
    <3>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
      /\ AbsDrainOwed[L] = DrainOwedOf(L)
      BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
    <3>8. S!Read(L)
      BY <1>6, <2>2, <3>1, <3>3, <3>4, <3>5, <3>6, <3>7, <2>2 DEF SessionRead, S!Read, S!Held
    <3>. QED
      BY <3>8 DEF S!Next
  <2>. QED
    BY <2>1, <2>2
<1>7. ASSUME NEW L \in Links, Release(L) PROVE [S!Next]_S!vars
  <2>1. /\ CallOf(L)' = CallOf(L)
        /\ DrainOwedOf(L)' = (hostPh = "drained" /\ hostL = L)
        /\ (hostPh = "drained" /\ hostL = L) => DrainOwedOf(L)
        /\ m[L] \in {"Opening", "Open", "Blocked", "Closed"}
    BY <1>7 DEF Release, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>7 DEF Release, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G8, IdleTicket
  <2>3. AbsCall' = AbsCall
    BY <2>1, <2>2 DEF AbsCall
  <2>4. AbsDrainOwed' \in {AbsDrainOwed, [AbsDrainOwed EXCEPT ![L] = FALSE]}
    <3>1. CASE hostPh = "drained" /\ hostL = L
      <4>1. AbsDrainOwed' = AbsDrainOwed
        BY <3>1, <2>1, <2>2 DEF AbsDrainOwed
      <4>. QED
        BY <4>1
    <3>2. CASE ~(hostPh = "drained" /\ hostL = L)
      <4>1. AbsDrainOwed' = [AbsDrainOwed EXCEPT ![L] = FALSE]
        BY <3>2, <2>1, <2>2 DEF AbsDrainOwed
      <4>. QED
        BY <4>1
    <3>. QED
      BY <3>1, <3>2
  <2>5. AbsCloseCalled' = AbsCloseCalled
    BY <1>7 DEF Release, AbsCloseCalled
  <2>6. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
        /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>7. refusedFull' \in {refusedFull, [refusedFull EXCEPT ![L] = FALSE]}
    BY <1>7 DEF Release
  <2>8. CASE m[L] \in {"Opening", "Open", "Blocked"}
    <3>1. StOf(L) \in {"opening", "up"} /\ StOf(L)' = "closing"
      BY <1>7, <2>8 DEF Release, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. AbsSt' = [AbsSt EXCEPT ![L] = "closing"]
      BY <3>1, <2>2 DEF AbsSt
    <3>3. S!Release(L)
      BY <1>7, <2>3, <2>4, <2>5, <2>6, <2>7, <3>1, <3>2 DEF Release, S!Release
    <3>. QED
      BY <3>3 DEF S!Next
  <2>9. CASE m[L] = "Closed" /\ tcalls[L] = 0
    <3>1. StOf(L) = "gone" /\ CallOf(L) = "none" /\ StOf(L)' = "released"
      BY <1>7, <2>9 DEF Release, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. AbsSt' = [AbsSt EXCEPT ![L] = "released"]
      BY <3>1, <2>2 DEF AbsSt
    <3>3. S!Release(L)
      BY <1>7, <2>3, <2>4, <2>5, <2>6, <2>7, <3>1, <3>2 DEF Release, S!Release
    <3>. QED
      BY <3>3 DEF S!Next
  <2>10. CASE m[L] = "Closed" /\ tcalls[L] # 0 /\ (CallOf(L) # "none" \/ (hostPh # "idle" /\ hostL = L))
    <3>1. StOf(L) = "gone" /\ StOf(L)' = "leaving"
      BY <1>7, <2>10 DEF Release, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. AbsSt' = [AbsSt EXCEPT ![L] = "leaving"]
      BY <3>1, <2>2 DEF AbsSt
    <3>3. S!Release(L)
      BY <1>7, <2>3, <2>4, <2>5, <2>6, <2>7, <3>1, <3>2 DEF Release, S!Release
    <3>. QED
      BY <3>3 DEF S!Next
  <2>11. CASE m[L] = "Closed" /\ tcalls[L] # 0 /\ ~(CallOf(L) # "none" \/ (hostPh # "idle" /\ hostL = L))
    <3>1. StOf(L) = "gone" /\ CallOf(L) = "none" /\ StOf(L)' = "released"
      BY <1>7, <2>11 DEF Release, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. AbsSt' = [AbsSt EXCEPT ![L] = "released"]
      BY <3>1, <2>2 DEF AbsSt
    <3>3. S!Release(L)
      BY <1>7, <2>3, <2>4, <2>5, <2>6, <2>7, <3>1, <3>2 DEF Release, S!Release
    <3>. QED
      BY <3>3 DEF S!Next
  <2>. QED
    BY <2>1, <2>8, <2>9, <2>10, <2>11
<1>8. ASSUME NEW L \in Links, HostTakeClose(L) PROVE [S!Next]_S!vars
  <2>1. StOf(L)' = StOf(L) /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
    BY <1>8 DEF HostTakeClose, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>8 DEF HostTakeClose, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
  <2>3. AbsSt' = AbsSt
    BY <2>1, <2>2 DEF AbsSt
  <2>4. AbsCall' = AbsCall
    BY <2>1, <2>2 DEF AbsCall
  <2>5. AbsDrainOwed' = AbsDrainOwed
    BY <2>1, <2>2 DEF AbsDrainOwed
  <2>6. AbsCloseCalled' = AbsCloseCalled
    BY <1>8 DEF HostTakeClose, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. UNCHANGED S!vars
    BY <1>8, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF HostTakeClose, S!vars
  <2>. QED
    BY <2>8 DEF S!vars
<1>9. ASSUME NEW L \in Links, HostTakeDrained(L) PROVE [S!Next]_S!vars
  <2>1. StOf(L)' = StOf(L) /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
    BY <1>9 DEF HostTakeDrained, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>9 DEF HostTakeDrained, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
  <2>3. AbsSt' = AbsSt
    BY <2>1, <2>2 DEF AbsSt
  <2>4. AbsCall' = AbsCall
    BY <2>1, <2>2 DEF AbsCall
  <2>5. AbsDrainOwed' = AbsDrainOwed
    BY <2>1, <2>2 DEF AbsDrainOwed
  <2>6. AbsCloseCalled' = AbsCloseCalled
    BY <1>9 DEF HostTakeDrained, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. UNCHANGED S!vars
    BY <1>9, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF HostTakeDrained, S!vars
  <2>. QED
    BY <2>8 DEF S!vars
<1>10. ASSUME NEW L \in Links, ProgramOpenReturns(L) PROVE [S!Next]_S!vars
  <2>1. CallOf(L) = "open" /\ CallOf(L)' = "none" /\ DrainOwedOf(L)' = DrainOwedOf(L)
    /\ (StOf(L)' = StOf(L) \/ (StOf(L) = "leaving" /\ StOf(L)' = "released"))
    BY <1>10 DEF ProgramOpenReturns, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>10 DEF ProgramOpenReturns, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
  <2>3. AbsSt' \in S!Ended(L)
    <3>1. CASE StOf(L)' = StOf(L)
      <4>1. AbsSt' = AbsSt
        BY <3>1, <2>2 DEF AbsSt
      <4>. QED
        BY <4>1 DEF S!Ended
    <3>2. CASE StOf(L) = "leaving" /\ StOf(L)' = "released"
      <4>1. AbsSt[L] = "leaving" /\ AbsSt' = [AbsSt EXCEPT ![L] = "released"]
        BY <3>2, <2>2 DEF AbsSt
      <4>. QED
        BY <4>1 DEF S!Ended
    <3>. QED
      BY <2>1, <3>1, <3>2
  <2>4. AbsCall' = [AbsCall EXCEPT ![L] = "none"]
    BY <2>1, <2>2 DEF AbsCall
  <2>5. AbsDrainOwed' = AbsDrainOwed
    BY <2>1, <2>2 DEF AbsDrainOwed
  <2>6. AbsCloseCalled' = AbsCloseCalled
    BY <1>10 DEF ProgramOpenReturns, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. S!OpenEnd(L)
    BY <1>10, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF ProgramOpenReturns, S!OpenEnd
  <2>. QED
    BY <2>8 DEF S!Next
<1>11. ASSUME NEW L \in Links, ProgramCloseReturns(L) PROVE [S!Next]_S!vars
  <2>1. CallOf(L) = "close" /\ CallOf(L)' = "none" /\ DrainOwedOf(L)' = DrainOwedOf(L)
    /\ StOf(L)' = "released"
    BY <1>11 DEF ProgramCloseReturns, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>11 DEF ProgramCloseReturns, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
  <2>3. AbsSt' = [AbsSt EXCEPT ![L] = "released"]
    BY <2>1, <2>2 DEF AbsSt
  <2>4. AbsCall' = [AbsCall EXCEPT ![L] = "none"]
    BY <2>1, <2>2 DEF AbsCall
  <2>5. AbsDrainOwed' = AbsDrainOwed
    BY <2>1, <2>2 DEF AbsDrainOwed
  <2>6. AbsCloseCalled' = AbsCloseCalled
    BY <1>11 DEF ProgramCloseReturns, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. S!CloseEnd(L)
    BY <1>11, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF ProgramCloseReturns, S!CloseEnd
  <2>. QED
    BY <2>8 DEF S!Next
<1>12. ASSUME NEW L \in Links, ProgramDrainedReturns(L) PROVE [S!Next]_S!vars
  <2>1. CallOf(L) = "drained" /\ CallOf(L)' = "none" /\ DrainOwedOf(L)' = DrainOwedOf(L)
    /\ (StOf(L)' = StOf(L) \/ (StOf(L) = "leaving" /\ StOf(L)' = "released"))
    BY <1>12 DEF ProgramDrainedReturns, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>12 DEF ProgramDrainedReturns, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
  <2>3. AbsSt' \in S!Ended(L)
    <3>1. CASE StOf(L)' = StOf(L)
      <4>1. AbsSt' = AbsSt
        BY <3>1, <2>2 DEF AbsSt
      <4>. QED
        BY <4>1 DEF S!Ended
    <3>2. CASE StOf(L) = "leaving" /\ StOf(L)' = "released"
      <4>1. AbsSt[L] = "leaving" /\ AbsSt' = [AbsSt EXCEPT ![L] = "released"]
        BY <3>2, <2>2 DEF AbsSt
      <4>. QED
        BY <4>1 DEF S!Ended
    <3>. QED
      BY <2>1, <3>1, <3>2
  <2>4. AbsCall' = [AbsCall EXCEPT ![L] = "none"]
    BY <2>1, <2>2 DEF AbsCall
  <2>5. AbsDrainOwed' = AbsDrainOwed
    BY <2>1, <2>2 DEF AbsDrainOwed
  <2>6. AbsCloseCalled' = AbsCloseCalled
    BY <1>12 DEF ProgramDrainedReturns, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. S!DrainedEnd(L)
    BY <1>12, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF ProgramDrainedReturns, S!DrainedEnd
  <2>. QED
    BY <2>8 DEF S!Next
<1>13. ASSUME NEW L \in Links, Connected(L) PROVE [S!Next]_S!vars
  <2>1. StOf(L) = "opening" /\ StOf(L)' = "up" /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
    BY <1>13 DEF Connected, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>13 DEF Connected, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
  <2>3. AbsSt' = [AbsSt EXCEPT ![L] = "up"]
    BY <2>1, <2>2 DEF AbsSt
  <2>4. AbsCall' = AbsCall
    BY <2>1, <2>2 DEF AbsCall
  <2>5. AbsDrainOwed' = AbsDrainOwed
    BY <2>1, <2>2 DEF AbsDrainOwed
  <2>6. AbsCloseCalled' = AbsCloseCalled
    BY <1>13 DEF Connected, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. S!Up(L)
    BY <1>13, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF Connected, S!Up
  <2>. QED
    BY <2>8 DEF S!Next
<1>14. ASSUME NEW L \in Links, ProgramClosed(L) PROVE [S!Next]_S!vars
  <2>1. CASE m[L] \in {"Opening", "Open", "Blocked"}
    <3>1. StOf(L) \in {"opening", "up"} /\ StOf(L)' = "gone" /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
      BY <1>14, <2>1 DEF ProgramClosed, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
      BY <1>14, <2>1 DEF ProgramClosed, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
    <3>3. AbsSt' = [AbsSt EXCEPT ![L] = "gone"]
      BY <3>1, <3>2 DEF AbsSt
    <3>4. AbsCall' = AbsCall
      BY <3>1, <3>2 DEF AbsCall
    <3>5. AbsDrainOwed' = AbsDrainOwed
      BY <3>1, <3>2 DEF AbsDrainOwed
    <3>6. AbsCloseCalled' = AbsCloseCalled
      BY <1>14, <2>1 DEF ProgramClosed, AbsCloseCalled
    <3>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
      /\ AbsDrainOwed[L] = DrainOwedOf(L)
      BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
    <3>8. S!Gone(L)
      BY <1>14, <2>1, <3>1, <3>3, <3>4, <3>5, <3>6, <3>7 DEF ProgramClosed, S!Gone
    <3>. QED
      BY <3>8 DEF S!Next
  <2>2. CASE m[L] = "Closing"
    <3>1. StOf(L)' = StOf(L) /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
      BY <1>14, <2>2 DEF ProgramClosed, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
      BY <1>14, <2>2 DEF ProgramClosed, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
    <3>3. AbsSt' = AbsSt
      BY <3>1, <3>2 DEF AbsSt
    <3>4. AbsCall' = AbsCall
      BY <3>1, <3>2 DEF AbsCall
    <3>5. AbsDrainOwed' = AbsDrainOwed
      BY <3>1, <3>2 DEF AbsDrainOwed
    <3>6. AbsCloseCalled' = AbsCloseCalled
      BY <1>14, <2>2 DEF ProgramClosed, AbsCloseCalled
    <3>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
      /\ AbsDrainOwed[L] = DrainOwedOf(L)
      BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
    <3>8. UNCHANGED S!vars
      BY <1>14, <2>2, <3>1, <3>3, <3>4, <3>5, <3>6, <3>7 DEF ProgramClosed, S!vars
    <3>. QED
      BY <3>8 DEF S!vars
  <2>. QED
    BY <1>14, <2>1, <2>2 DEF ProgramClosed, Held, Machine, TV1
<1>15. ASSUME NEW L \in Links, Writable(L) PROVE [S!Next]_S!vars
  <2>1. StOf(L) \notin {"none", "released"} /\ StOf(L)' = StOf(L) /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
    BY <1>15 DEF Writable, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>15 DEF Writable, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
  <2>3. AbsSt' = AbsSt
    BY <2>1, <2>2 DEF AbsSt
  <2>4. AbsCall' = AbsCall
    BY <2>1, <2>2 DEF AbsCall
  <2>5. AbsDrainOwed' = AbsDrainOwed
    BY <2>1, <2>2 DEF AbsDrainOwed
  <2>6. AbsCloseCalled' = AbsCloseCalled
    BY <1>15 DEF Writable, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. S!Writable(L)
    BY <1>15, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF Writable, S!Writable, S!Held
  <2>. QED
    BY <2>8 DEF S!Next
<1>16. ASSUME NEW L \in Links, Hand(L) PROVE [S!Next]_S!vars
  <2>0. PICK k \in 1..(MaxIn - given[L]) :
          IF m[L] \in {"Open", "Blocked"} /\ k <= Queue
          THEN IF handed[L] # read[L] /\ handed[L] - read[L] + k > Queue
               THEN /\ refusedFull' = [refusedFull EXCEPT ![L] = TRUE]
                    /\ waitsDrained' = [waitsDrained EXCEPT ![L] = TRUE]
                    /\ handed' = IF RefuseTakesNothing THEN handed
                                 ELSE [handed EXCEPT ![L] = read[L] + Queue]
                    /\ UNCHANGED given
               ELSE /\ handed' = [handed EXCEPT ![L] = @ + k]
                    /\ given' = [given EXCEPT ![L] = @ + k]
                    /\ UNCHANGED <<refusedFull, waitsDrained>>
          ELSE UNCHANGED <<handed, given, refusedFull, waitsDrained>>
    BY <1>16 DEF Hand
  <2>1. CASE m[L] \in {"Open", "Blocked"}
    <3>1. StOf(L) = "up" /\ StOf(L)' = StOf(L) /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
      BY <1>16, <2>1 DEF Hand, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
      BY <1>16, <2>1 DEF Hand, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
    <3>3. AbsSt' = AbsSt
      BY <3>1, <3>2 DEF AbsSt
    <3>4. AbsCall' = AbsCall
      BY <3>1, <3>2 DEF AbsCall
    <3>5. AbsDrainOwed' = AbsDrainOwed
      BY <3>1, <3>2 DEF AbsDrainOwed
    <3>6. AbsCloseCalled' = AbsCloseCalled
      BY <1>16, <2>1 DEF Hand, AbsCloseCalled
    <3>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
      /\ AbsDrainOwed[L] = DrainOwedOf(L)
      BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
    <3>8. S!Hand(L)
      BY <1>16, <2>1, <3>1, <3>3, <3>4, <3>5, <3>6, <3>7, <2>0 DEF Hand, S!Hand, S!Held
    <3>. QED
      BY <3>8 DEF S!Next
  <2>2. CASE m[L] \notin {"Open", "Blocked"}
    <3>1. StOf(L)' = StOf(L) /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
      BY <1>16, <2>2 DEF Hand, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
      BY <1>16, <2>2 DEF Hand, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
    <3>3. AbsSt' = AbsSt
      BY <3>1, <3>2 DEF AbsSt
    <3>4. AbsCall' = AbsCall
      BY <3>1, <3>2 DEF AbsCall
    <3>5. AbsDrainOwed' = AbsDrainOwed
      BY <3>1, <3>2 DEF AbsDrainOwed
    <3>6. AbsCloseCalled' = AbsCloseCalled
      BY <1>16, <2>2 DEF Hand, AbsCloseCalled
    <3>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
      /\ AbsDrainOwed[L] = DrainOwedOf(L)
      BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
    <3>8. UNCHANGED S!vars
      BY <1>16, <2>2, <3>1, <3>3, <3>4, <3>5, <3>6, <3>7, <2>0 DEF Hand, S!vars
    <3>. QED
      BY <3>8 DEF S!vars
  <2>. QED
    BY <2>1, <2>2
<1>17. ASSUME NEW w \in Writers, NEW l \in Links, BeginSend(w, l) PROVE [S!Next]_S!vars
  <2> USE <1>17
  <2>0. tk[w] = IdleTicket /\ ~sending[l]
    BY DEF BeginSend, G2
  <2>p. PICK n \in 1..(wanted[l] - off[l]) :
          /\ tk' = [tk EXCEPT ![w] = [ph |-> "out", l |-> l, seen |-> writables[l], n |-> n,
                                       ans |-> "none", k |-> 0]]
          /\ offEnd' = [offEnd EXCEPT ![l] = off[l] + n]
    BY DEF BeginSend
  <2>q. \A v \in Writers : tk'[v] = IF v = w THEN [ph |-> "out", l |-> l, seen |-> writables[l],
                                                    n |-> n, ans |-> "none", k |-> 0]
                                    ELSE tk[v]
    BY <2>p DEF TypeOK, TV22
  <2>r. \A v \in Writers, i \in Links : OnLink(v, i)' <=> (IF v = w THEN i = l ELSE OnLink(v, i))
    BY <2>q DEF OnLink
  <2>s. \A i \in Links : SendHeld(i)' <=> (i = l \/ SendHeld(i))
    BY <2>r, <2>0, Assumptions DEF SendHeld, OnLink, IdleTicket
  <2>t. \A i \in Links : (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)' <=> (i = l \/ (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i))
    BY <2>q, <2>0 DEF IdleTicket
  <2>u. \A i \in Links : /\ ProgramBusy(i)' <=> (i = l \/ ProgramBusy(i))
                         /\ Busy(i)' <=> (i = l \/ Busy(i))
                         /\ HostHolds(i)' <=> HostHolds(i)
    BY <2>s, <2>t DEF BeginSend, ProgramBusy, Busy, HostHolds
  <2>v. ~SendHeld(l)
    BY <2>0 DEF LinkInv, L8
  <2>b. PICK L \in Links : L = l
    OBVIOUS
  <2>1. /\ StOf(L) = "up" /\ CallOf(L) = "none" /\ StOf(L)' = StOf(L) /\ CallOf(L)' = "send"
    /\ DrainOwedOf(L)' = DrainOwedOf(L) /\ off[L] = taken[L] /\ ~fatal[L]
    /\ ~(blockedAns[L] /\ ~writableSince[L])
    BY <1>17, <2>b, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>17, <2>b, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
  <2>3. AbsSt' = AbsSt
    BY <2>1, <2>2 DEF AbsSt
  <2>4. AbsCall' = [AbsCall EXCEPT ![L] = "send"]
    BY <2>1, <2>2 DEF AbsCall
  <2>5. AbsDrainOwed' = AbsDrainOwed
    BY <2>1, <2>2 DEF AbsDrainOwed
  <2>6. AbsCloseCalled' = AbsCloseCalled
    BY <1>17, <2>b, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. S!SendBegin(L)
    BY <1>17, <2>b, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF BeginSend, S!SendBegin
  <2>. QED
    BY <2>8 DEF S!Next
<1>18. ASSUME NEW w \in Writers, ProgramSendReturns(w) PROVE [S!Next]_S!vars
  <2> USE <1>18
  <2> DEFINE t == tk[w]
              ll == t.l
  <2>0. t.ph = "out" /\ ll \in Links /\ OnLink(w, ll) /\ t.ans = "none" /\ t.k = 0 /\ t.n >= 1
    BY DEF ProgramSendReturns, G1, G5, OnLink
  <2>q. /\ \A v \in Writers \ {w} : tk'[v] = tk[v]
        /\ tk'[w].ph = "back" /\ tk'[w].l = ll /\ tk'[w].n = t.n /\ tk'[w].seen = t.seen
        /\ tk' \in [Writers -> Ticket]
    BY DEF ProgramSendReturns, TypeOK, TV22, Ticket, Answers
  <2>r. \A v \in Writers, i \in Links : OnLink(v, i)' <=> OnLink(v, i)
    BY <2>q, <2>0 DEF OnLink
  <2>s. \A i \in Links : SendHeld(i)' <=> SendHeld(i)
    BY <2>r DEF SendHeld
  <2>t. \A i \in Links : (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)' <=> (i # ll /\ (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i))
    BY <2>q, <2>0 DEF G3, OnLink
  <2>u. \A i \in Links : /\ ProgramBusy(i)' <=> (i # ll /\ ProgramBusy(i))
                         /\ Busy(i)' <=> Busy(i)
                         /\ HostHolds(i)' <=> HostHolds(i)
    BY <2>s, <2>t, <2>0 DEF ProgramSendReturns, ProgramBusy, Busy, HostHolds, LinkInv, L3, L5, SendHeld
  <2>v. SendHeld(ll) /\ ~HostHolds(ll) /\ ~closeOut[ll] /\ ~drainOut[ll] /\ ~openOut[ll]
        /\ calls[ll] = 1
    BY <2>0 DEF SendHeld, LinkInv, L2, L3, L5, ProgramBusy
  <2>w. \/ \E k \in 1..t.n : /\ tk'[w].ans = "took" /\ tk'[w].k = k
                             /\ taken' = [taken EXCEPT ![ll] = @ + k]
                             /\ owesWritable' = owesWritable
        \/ /\ tk'[w].ans = "block" /\ tk'[w].k = 0 /\ taken' = taken
           /\ owesWritable' = [owesWritable EXCEPT ![ll] = TRUE]
        \/ /\ tk'[w].ans \in {"closed", "failed"} /\ tk'[w].k = 0 /\ taken' = taken
           /\ owesWritable' = owesWritable
    BY <2>0 DEF ProgramSendReturns, TypeOK, TV22, Ticket
  <2>b. PICK L \in Links : L = ll
    BY <2>0
  <2>d. (\E k \in 1..tk[w].n : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "took", !.k = k]] /\ taken' = [taken EXCEPT ![L] = @ + k] /\ fatal' = (IF L \in Datagram /\ k < tk[w].n THEN [fatal EXCEPT ![L] = TRUE] ELSE fatal) /\ UNCHANGED <<blocks, owesWritable, blockedAns>>) \/ (blocks[L] < MaxBlocks /\ tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "block"]] /\ blocks' = [blocks EXCEPT ![L] = @ + 1] /\ owesWritable' = [owesWritable EXCEPT ![L] = TRUE] /\ blockedAns' = [blockedAns EXCEPT ![L] = TRUE] /\ UNCHANGED <<taken, fatal>>) \/ (\E a \in {"closed", "failed"} : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = a]] /\ fatal' = [fatal EXCEPT ![L] = TRUE] /\ UNCHANGED <<taken, blocks, owesWritable, blockedAns>>)
    BY <2>b DEF ProgramSendReturns
  <2>V1. CallOf(L) = "send"
    BY <2>b, <2>0, <2>v DEF CallOf, OnLink
  <2>V2. CallOf(L)' = "none"
    BY <2>b, <2>t, <2>v DEF ProgramSendReturns, CallOf
  <2>V3. DrainOwedOf(L)' = DrainOwedOf(L)
    BY DEF ProgramSendReturns, DrainOwedOf
  <2>V4. (StOf(L)' = StOf(L) \/ (StOf(L) = "leaving" /\ StOf(L)' = "released"))
    BY <2>V1, <2>V2, <2>b, <2>v DEF ProgramSendReturns, StOf, HostHolds
  <2>V5. offEnd[L] - taken[L] = tk[w].n /\ tk[w].n \in Nat \ {0} /\ tk[w] \in Ticket
    BY <2>b, <2>0 DEF LinkInv, L11, TV20, TV21, TV22, TV23, Ticket, OnLink
  <2>1. CASE (\E k \in 1..tk[w].n : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "took", !.k = k]] /\ taken' = [taken EXCEPT ![L] = @ + k] /\ fatal' = (IF L \in Datagram /\ k < tk[w].n THEN [fatal EXCEPT ![L] = TRUE] ELSE fatal) /\ UNCHANGED <<blocks, owesWritable, blockedAns>>)
    <3>0. \E k \in 1..(offEnd[L] - taken[L]) :
             /\ taken' = [taken EXCEPT ![L] = @ + k]
             /\ fatal' = IF L \in Datagram /\ k < offEnd[L] - taken[L] THEN [fatal EXCEPT ![L] = TRUE]
                         ELSE fatal
             /\ UNCHANGED blockedAns
      BY <2>1, <2>V5
    <3>1. /\ CallOf(L) = "send" /\ CallOf(L)' = "none" /\ DrainOwedOf(L)' = DrainOwedOf(L)
      /\ (StOf(L)' = StOf(L) \/ (StOf(L) = "leaving" /\ StOf(L)' = "released"))
      /\ offEnd[L] - taken[L] = tk[w].n /\ tk[w].n \in Nat \ {0}
      BY <2>V1, <2>V2, <2>V3, <2>V4, <2>V5
    <3>2. \A j \in Links : j # L => /\ StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j)
                                   /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j]
      BY <1>18, <2>b, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>1 DEF ProgramSendReturns, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
    <3>3. AbsSt' \in S!Ended(L)
      <4>1. CASE StOf(L)' = StOf(L)
        <5>1. AbsSt' = AbsSt
          BY <4>1, <3>2 DEF AbsSt
        <5>. QED
          BY <5>1 DEF S!Ended
      <4>2. CASE StOf(L) = "leaving" /\ StOf(L)' = "released"
        <5>1. AbsSt[L] = "leaving" /\ AbsSt' = [AbsSt EXCEPT ![L] = "released"]
          BY <4>2, <3>2 DEF AbsSt
        <5>. QED
          BY <5>1 DEF S!Ended
      <4>. QED
        BY <3>1, <4>1, <4>2
    <3>4. AbsCall' = [AbsCall EXCEPT ![L] = "none"]
      BY <3>1, <3>2 DEF AbsCall
    <3>5. AbsDrainOwed' = AbsDrainOwed
      BY <3>1, <3>2 DEF AbsDrainOwed
    <3>6. AbsCloseCalled' = AbsCloseCalled
      BY <1>18, <2>b, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>1 DEF ProgramSendReturns, AbsCloseCalled
    <3>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
      /\ AbsDrainOwed[L] = DrainOwedOf(L)
      BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
    <3>8. S!SendEnd(L)
      BY <1>18, <2>b, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>1, <3>1, <3>3, <3>4, <3>5, <3>6, <3>7, <3>0 DEF ProgramSendReturns, S!SendEnd
    <3>. QED
      BY <3>8 DEF S!Next
  <2>2. CASE (blocks[L] < MaxBlocks /\ tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "block"]] /\ blocks' = [blocks EXCEPT ![L] = @ + 1] /\ owesWritable' = [owesWritable EXCEPT ![L] = TRUE] /\ blockedAns' = [blockedAns EXCEPT ![L] = TRUE] /\ UNCHANGED <<taken, fatal>>)
    <3>1. /\ CallOf(L) = "send" /\ CallOf(L)' = "none" /\ DrainOwedOf(L)' = DrainOwedOf(L)
      /\ (StOf(L)' = StOf(L) \/ (StOf(L) = "leaving" /\ StOf(L)' = "released"))
      /\ offEnd[L] - taken[L] = tk[w].n /\ tk[w].n \in Nat \ {0}
      BY <2>V1, <2>V2, <2>V3, <2>V4, <2>V5
    <3>2. \A j \in Links : j # L => /\ StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j)
                                   /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j]
      BY <1>18, <2>b, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>2 DEF ProgramSendReturns, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
    <3>3. AbsSt' \in S!Ended(L)
      <4>1. CASE StOf(L)' = StOf(L)
        <5>1. AbsSt' = AbsSt
          BY <4>1, <3>2 DEF AbsSt
        <5>. QED
          BY <5>1 DEF S!Ended
      <4>2. CASE StOf(L) = "leaving" /\ StOf(L)' = "released"
        <5>1. AbsSt[L] = "leaving" /\ AbsSt' = [AbsSt EXCEPT ![L] = "released"]
          BY <4>2, <3>2 DEF AbsSt
        <5>. QED
          BY <5>1 DEF S!Ended
      <4>. QED
        BY <3>1, <4>1, <4>2
    <3>4. AbsCall' = [AbsCall EXCEPT ![L] = "none"]
      BY <3>1, <3>2 DEF AbsCall
    <3>5. AbsDrainOwed' = AbsDrainOwed
      BY <3>1, <3>2 DEF AbsDrainOwed
    <3>6. AbsCloseCalled' = AbsCloseCalled
      BY <1>18, <2>b, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>2 DEF ProgramSendReturns, AbsCloseCalled
    <3>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
      /\ AbsDrainOwed[L] = DrainOwedOf(L)
      BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
    <3>8. S!SendEnd(L)
      BY <1>18, <2>b, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>2, <3>1, <3>3, <3>4, <3>5, <3>6, <3>7 DEF ProgramSendReturns, S!SendEnd
    <3>. QED
      BY <3>8 DEF S!Next
  <2>3. CASE (\E a \in {"closed", "failed"} : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = a]] /\ fatal' = [fatal EXCEPT ![L] = TRUE] /\ UNCHANGED <<taken, blocks, owesWritable, blockedAns>>)
    <3>1. /\ CallOf(L) = "send" /\ CallOf(L)' = "none" /\ DrainOwedOf(L)' = DrainOwedOf(L)
      /\ (StOf(L)' = StOf(L) \/ (StOf(L) = "leaving" /\ StOf(L)' = "released"))
      /\ offEnd[L] - taken[L] = tk[w].n /\ tk[w].n \in Nat \ {0}
      BY <2>V1, <2>V2, <2>V3, <2>V4, <2>V5
    <3>2. \A j \in Links : j # L => /\ StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j)
                                   /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j]
      BY <1>18, <2>b, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>3 DEF ProgramSendReturns, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
    <3>3. AbsSt' \in S!Ended(L)
      <4>1. CASE StOf(L)' = StOf(L)
        <5>1. AbsSt' = AbsSt
          BY <4>1, <3>2 DEF AbsSt
        <5>. QED
          BY <5>1 DEF S!Ended
      <4>2. CASE StOf(L) = "leaving" /\ StOf(L)' = "released"
        <5>1. AbsSt[L] = "leaving" /\ AbsSt' = [AbsSt EXCEPT ![L] = "released"]
          BY <4>2, <3>2 DEF AbsSt
        <5>. QED
          BY <5>1 DEF S!Ended
      <4>. QED
        BY <3>1, <4>1, <4>2
    <3>4. AbsCall' = [AbsCall EXCEPT ![L] = "none"]
      BY <3>1, <3>2 DEF AbsCall
    <3>5. AbsDrainOwed' = AbsDrainOwed
      BY <3>1, <3>2 DEF AbsDrainOwed
    <3>6. AbsCloseCalled' = AbsCloseCalled
      BY <1>18, <2>b, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>3 DEF ProgramSendReturns, AbsCloseCalled
    <3>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
      /\ AbsDrainOwed[L] = DrainOwedOf(L)
      BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
    <3>8. S!SendEnd(L)
      BY <1>18, <2>b, <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w, <2>3, <3>1, <3>3, <3>4, <3>5, <3>6, <3>7 DEF ProgramSendReturns, S!SendEnd
    <3>. QED
      BY <3>8 DEF S!Next
  <2>. QED
    BY <2>d, <2>1, <2>2, <2>3
<1>19. ASSUME NEW w \in Writers, SendAnswered(w) PROVE [S!Next]_S!vars
  <2> USE <1>19
  <2> DEFINE t == tk[w]
              ll == t.l
  <2>0. t.ph = "back" /\ ll \in Links /\ OnLink(w, ll) /\ t.ans # "none"
    BY DEF SendAnswered, G1, G4, OnLink
  <2>p. tk' = [tk EXCEPT ![w] = IdleTicket]
    BY DEF SendAnswered
  <2>q. \A v \in Writers : tk'[v] = IF v = w THEN IdleTicket ELSE tk[v]
    BY <2>p DEF TypeOK, TV22
  <2>r. \A v \in Writers, i \in Links : OnLink(v, i)' <=> (v # w /\ OnLink(v, i))
    BY <2>q, Assumptions DEF OnLink, IdleTicket
  <2>s. \A i \in Links : SendHeld(i)' <=> (i # ll /\ SendHeld(i))
    <3>1. \A v \in Writers : OnLink(v, ll) => v = w
      BY <2>0 DEF G3
    <3>2. \A i \in Links : (\E v \in Writers : v # w /\ OnLink(v, i))
                              <=> (i # ll /\ \E v \in Writers : OnLink(v, i))
      BY <3>1, <2>0 DEF OnLink
    <3>. QED
      BY <2>r, <3>2 DEF SendHeld
  <2>t. \A i \in Links : (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)' <=> (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)
    BY <2>q, <2>0 DEF IdleTicket
  <2>u. \A i \in Links : /\ ProgramBusy(i)' <=> ProgramBusy(i)
                         /\ Busy(i)' <=> (IF i = ll THEN openOut[i] \/ openAns[i] # "none"
                                                         \/ HostHolds(i) \/ closeOut[i] \/ drainOut[i]
                                          ELSE Busy(i))
                         /\ HostHolds(i)' <=> HostHolds(i)
    BY <2>s, <2>t DEF SendAnswered, ProgramBusy, Busy, HostHolds
  <2>v. SendHeld(ll) /\ ~HostHolds(ll) /\ ~closeOut[ll] /\ ~drainOut[ll] /\ openAns[ll] = "none"
        /\ ~openOut[ll] /\ sending[ll] /\ tcalls[ll] = 1
    BY <2>0 DEF SendHeld, LinkInv, L1, L3, L4, L5, L8, Busy
  <2>b. PICK L \in Links : L = ll
    BY <2>0
  <2>1. CASE ~freed[L] /\ m[L] = "Open" /\ ((tk[w].ans = "took" /\ L \in Datagram /\ tk[w].k < tk[w].n) \/ tk[w].ans \in {"closed", "failed"})
    <3>1. StOf(L) = "up" /\ StOf(L)' = "gone" /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
      BY <1>19, <2>b, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>1 DEF SendAnswered, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
      BY <1>19, <2>b, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>1 DEF SendAnswered, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
    <3>3. AbsSt' = [AbsSt EXCEPT ![L] = "gone"]
      BY <3>1, <3>2 DEF AbsSt
    <3>4. AbsCall' = AbsCall
      BY <3>1, <3>2 DEF AbsCall
    <3>5. AbsDrainOwed' = AbsDrainOwed
      BY <3>1, <3>2 DEF AbsDrainOwed
    <3>6. AbsCloseCalled' = AbsCloseCalled
      BY <1>19, <2>b, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>1 DEF SendAnswered, AbsCloseCalled
    <3>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
      /\ AbsDrainOwed[L] = DrainOwedOf(L)
      BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
    <3>8. S!Gone(L)
      BY <1>19, <2>b, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>1, <3>1, <3>3, <3>4, <3>5, <3>6, <3>7 DEF SendAnswered, S!Gone
    <3>. QED
      BY <3>8 DEF S!Next
  <2>2. CASE ~(~freed[L] /\ m[L] = "Open" /\ ((tk[w].ans = "took" /\ L \in Datagram /\ tk[w].k < tk[w].n) \/ tk[w].ans \in {"closed", "failed"}))
    <3>1. StOf(L)' = StOf(L) /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
      BY <1>19, <2>b, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>2 DEF SendAnswered, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
      BY <1>19, <2>b, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>2 DEF SendAnswered, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
    <3>3. AbsSt' = AbsSt
      BY <3>1, <3>2 DEF AbsSt
    <3>4. AbsCall' = AbsCall
      BY <3>1, <3>2 DEF AbsCall
    <3>5. AbsDrainOwed' = AbsDrainOwed
      BY <3>1, <3>2 DEF AbsDrainOwed
    <3>6. AbsCloseCalled' = AbsCloseCalled
      BY <1>19, <2>b, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>2 DEF SendAnswered, AbsCloseCalled
    <3>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
      /\ AbsDrainOwed[L] = DrainOwedOf(L)
      BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
    <3>8. UNCHANGED S!vars
      BY <1>19, <2>b, <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>2, <3>1, <3>3, <3>4, <3>5, <3>6, <3>7 DEF SendAnswered, S!vars
    <3>. QED
      BY <3>8 DEF S!vars
  <2>. QED
    BY <2>1, <2>2
<1>20. ASSUME HostCall PROVE [S!Next]_S!vars
  <2>a. hostL \in Links
    BY <1>20 DEF HostCall, TV17, TV18, G8
  <2>b. PICK L \in Links : L = hostL
    BY <2>a
  <2>1. CASE hostPh = "close"
    <3>1. /\ StOf(L) = "closing" /\ CallOf(L) = "none" /\ closeCalls[L] = 0 /\ StOf(L)' = "closing"
      /\ CallOf(L)' = "close" /\ closeCalls'[L] = 1 /\ DrainOwedOf(L)' = DrainOwedOf(L)
      BY <1>20, <2>b, <2>1 DEF HostCall, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
      BY <1>20, <2>b, <2>1 DEF HostCall, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
    <3>3. AbsSt' = AbsSt
      BY <3>1, <3>2 DEF AbsSt
    <3>4. AbsCall' = [AbsCall EXCEPT ![L] = "close"]
      BY <3>1, <3>2 DEF AbsCall
    <3>5. AbsDrainOwed' = AbsDrainOwed
      BY <3>1, <3>2 DEF AbsDrainOwed
    <3>6. AbsCloseCalled' = [AbsCloseCalled EXCEPT ![L] = TRUE]
      BY <3>1, <3>2 DEF AbsCloseCalled
    <3>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
      /\ AbsDrainOwed[L] = DrainOwedOf(L)
      BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
    <3>8. S!CloseBegin(L)
      BY <1>20, <2>b, <2>1, <3>1, <3>3, <3>4, <3>5, <3>6, <3>7 DEF HostCall, S!CloseBegin
    <3>. QED
      BY <3>8 DEF S!Next
  <2>2. CASE hostPh = "drained"
    <3>1. /\ StOf(L) \notin {"none", "released"} /\ CallOf(L) = "none" /\ closeCalls[L] = 0 /\ DrainOwedOf(L)
      /\ StOf(L)' = StOf(L) /\ CallOf(L)' = "drained" /\ DrainOwedOf(L)' = FALSE
      BY <1>20, <2>b, <2>2 DEF HostCall, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
      BY <1>20, <2>b, <2>2 DEF HostCall, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G8, IdleTicket
    <3>3. AbsSt' = AbsSt
      BY <3>1, <3>2 DEF AbsSt
    <3>4. AbsCall' = [AbsCall EXCEPT ![L] = "drained"]
      BY <3>1, <3>2 DEF AbsCall
    <3>5. AbsDrainOwed' = [AbsDrainOwed EXCEPT ![L] = FALSE]
      BY <3>1, <3>2 DEF AbsDrainOwed
    <3>6. AbsCloseCalled' = AbsCloseCalled
      BY <1>20, <2>b, <2>2 DEF HostCall, AbsCloseCalled
    <3>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
      /\ AbsDrainOwed[L] = DrainOwedOf(L)
      BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
    <3>8. S!DrainedBegin(L)
      BY <1>20, <2>b, <2>2, <3>1, <3>3, <3>4, <3>5, <3>6, <3>7 DEF HostCall, S!DrainedBegin, S!Held
    <3>. QED
      BY <3>8 DEF S!Next
  <2>. QED
    BY <1>20, <2>1, <2>2 DEF HostCall, TV17
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6, <1>7, <1>8, <1>9, <1>10, <1>11, <1>12, <1>13, <1>14, <1>15, <1>16, <1>17, <1>18, <1>19, <1>20 DEF Next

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
