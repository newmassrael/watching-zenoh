---- MODULE AppTransportRefStepRelease ----
(***************************************************************************)
(* Release keeps RefInv, and is a step of the promise or leaves its         *)
(* mapped state as it was.                                                 *)
(* Each SMT obligation is bounded by a deterministic z3 rlimit budget,     *)
(* USE SMTT("r10") below (30,000,000), never by a wall-clock timeout.      *)
(***************************************************************************)
EXTENDS AppTransportProofBase

USE SMTT("r10")

THEOREM RefInvStepRelease == ASSUME IndInv, RefInv, NEW L \in Links, Release(L) PROVE RefInv'
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1>1. ASSUME NEW j \in Links PROVE R1(j)'
  BY DEF Release, Orphans, RelM, RelCd, RelDd, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>2. ASSUME NEW j \in Links PROVE R2(j)'
  BY DEF Release, Orphans, RelM, RelCd, RelDd, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>3. ASSUME NEW j \in Links PROVE R3(j)'
  BY DEF Release, Orphans, RelM, RelCd, RelDd, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>4. ASSUME NEW j \in Links PROVE R4(j)'
  BY DEF Release, Orphans, RelM, RelCd, RelDd, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>5. ASSUME NEW j \in Links PROVE R5(j)'
  BY DEF Release, Orphans, RelM, RelCd, RelDd, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>6. ASSUME NEW j \in Links PROVE R6(j)'
  BY DEF Release, Orphans, RelM, RelCd, RelDd, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6 DEF RefInv

THEOREM RefStepRelease == ASSUME IndInv, RefInv, NEW L \in Links, Release(L) PROVE [S!Next]_S!vars
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1>0. /\ Orphans(L) = {a \in Accepts : waiting[a] /\ AcceptedOn[a] = L}
      /\ Orphans(L) \subseteq Links /\ L \notin Orphans(L)
      /\ \A j \in Orphans(L) : waiting[j]
  BY DEF Orphans, Release
<1>1. ASSUME NEW j \in {L} \cup Orphans(L)
      PROVE /\ j \in Links /\ m[j] \in {"Opening", "Open", "Blocked", "Closed", "Refused"} /\ ~released[j]
            /\ ~freed[j] /\ StOf(j) \in {"opening", "up", "gone"}
            /\ CallOf(j)' = CallOf(j)
            /\ DrainOwedOf(j)' = (hostPh = "drained" /\ hostL = j)
            /\ ((hostPh = "drained" /\ hostL = j) => DrainOwedOf(j))
  <2>1. j \in Links /\ (j = L \/ waiting[j])
    BY <1>0
  <2>2. ~released[j] /\ ~freed[j] /\ m[j] # "None"
    BY <2>1 DEF Release, LinkInv, L37
  <2>3. m[j] \in {"Opening", "Open", "Blocked", "Closed", "Refused"}
    BY <2>1, <2>2 DEF TV1, Machine, Gone, Ended, EndOf, LinkInv, L19
  <2>4. StOf(j) \in {"opening", "up", "gone"}
    BY <2>1, <2>2, <2>3 DEF StOf, LinkInv, L20, L24, L25
  <2>5. CallOf(j)' = CallOf(j)
    BY DEF Release, CallOf
  <2>6. DrainOwedOf(j)' = (hostPh = "drained" /\ hostL = j)
    BY <2>1 DEF Release, RelDd, DrainOwedOf
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF DrainOwedOf
<1>2. \A j \in Links : j \notin {L} \cup Orphans(L) =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j))
  BY DEF Release, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G8, IdleTicket
<1>3. ASSUME NEW j \in {L} \cup Orphans(L)
      PROVE StOf(j)' \in (IF StOf(j) # "gone" THEN {"closing"}
                          ELSE IF CallOf(j) = "none" THEN {"leaving", "released"}
                          ELSE {"leaving"})
  <2>0. /\ j \in Links /\ ~released[j] /\ ~freed[j]
        /\ m'[j] = RelM(j) /\ closeDue'[j] = RelCd(j) /\ drainDue'[j] = FALSE /\ released'[j]
        /\ freed'[j] = Done(j, RelM(j), TRUE, RelCd(j), FALSE, hostPh, hostL, tcalls[j])
    BY <1>0, <1>1 DEF Release, RelDd
  <2>1. CASE m[j] \in {"Opening", "Open", "Blocked"}
    <3>1. StOf(j) \in {"opening", "up"} /\ StOf(j)' = "closing"
      BY <2>0, <2>1 DEF Release, RelM, RelCd, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
    <3>. QED
      BY <3>1
  <2>2. CASE m[j] \in Ended /\ tcalls[j] = 0
    <3>1. StOf(j) = "gone" /\ CallOf(j) = "none" /\ StOf(j)' = "released"
      BY <2>0, <2>2 DEF Release, RelM, RelCd, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
    <3>. QED
      BY <3>1
  <2>3. CASE m[j] \in Ended /\ tcalls[j] # 0 /\ (CallOf(j) # "none" \/ (hostPh # "idle" /\ hostL = j))
    <3>1. StOf(j) = "gone" /\ StOf(j)' = "leaving"
      BY <2>0, <2>3, <1>1 DEF Release, RelM, RelCd, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
    <3>. QED
      BY <3>1
  <2>4. CASE m[j] \in Ended /\ tcalls[j] # 0 /\ ~(CallOf(j) # "none" \/ (hostPh # "idle" /\ hostL = j))
    <3>1. StOf(j) = "gone" /\ CallOf(j) = "none" /\ StOf(j)' = "released"
      BY <2>0, <2>4, <1>1 DEF Release, RelM, RelCd, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
    <3>. QED
      BY <3>1
  <2>5. m[j] \in {"Opening", "Open", "Blocked"} \/ m[j] \in Ended
    BY <1>1 DEF Ended
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5
<1>4. /\ \A j \in Links : AbsSt[j] = StOf(j) /\ AbsCall[j] = CallOf(j)
      /\ \A j \in Links : AbsDrainOwed[j] = DrainOwedOf(j)
      /\ \A j \in Links : AbsSt'[j] = StOf(j)' /\ AbsDrainOwed'[j] = DrainOwedOf(j)'
  BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
<1>5. AbsCall' = AbsCall /\ AbsCloseCalled' = AbsCloseCalled
  BY <1>1, <1>2 DEF Release, AbsCall, AbsCloseCalled
<1>6. \E g \in [{L} \cup Orphans(L) -> S!States] :
        /\ \A j \in {L} \cup Orphans(L) : g[j] \in S!LetGo(j)
        /\ AbsSt' = [j \in Links |-> IF j \in {L} \cup Orphans(L) THEN g[j] ELSE AbsSt[j]]
  <2> DEFINE g == [j \in {L} \cup Orphans(L) |-> StOf(j)']
  <2>1. \A j \in {L} \cup Orphans(L) : g[j] \in S!LetGo(j)
    BY <1>3, <1>4, <1>0 DEF S!LetGo
  <2>2. g \in [{L} \cup Orphans(L) -> S!States]
    BY <1>3 DEF S!States
  <2>3. AbsSt' = [j \in Links |-> IF j \in {L} \cup Orphans(L) THEN g[j] ELSE AbsSt[j]]
    BY <1>2, <1>4, <1>0 DEF AbsSt
  <2>. QED
    BY <2>1, <2>2, <2>3
<1>7. \E dz \in SUBSET ({L} \cup Orphans(L)) :
        AbsDrainOwed' = [j \in Links |-> IF j \in dz THEN FALSE ELSE AbsDrainOwed[j]]
  <2> DEFINE dz == {j \in {L} \cup Orphans(L) : ~(hostPh = "drained" /\ hostL = j)}
  <2>1. AbsDrainOwed' = [j \in Links |-> IF j \in dz THEN FALSE ELSE AbsDrainOwed[j]]
    BY <1>1, <1>2, <1>4, <1>0 DEF AbsDrainOwed
  <2>2. dz \in SUBSET ({L} \cup Orphans(L))
    OBVIOUS
  <2> WITNESS dz \in SUBSET ({L} \cup Orphans(L))
  <2>. QED
    BY <2>1
<1>8. /\ refusedFull' = [j \in Links |-> IF j \in {L} \cup Orphans(L) THEN FALSE ELSE refusedFull[j]]
      /\ waiting' = [j \in Links |-> IF j \in {L} \cup Orphans(L) THEN FALSE ELSE waiting[j]]
      /\ \A j \in {L} \cup Orphans(L) : AbsSt[j] \in {"opening", "up", "gone"}
      /\ AbsSt[L] \in {"opening", "up", "gone"} /\ ~waiting[L]
  BY <1>1, <1>4 DEF Release
<1>9. S!Release(L)
  <2>1. {L} \cup {a \in Accepts : waiting[a] /\ AcceptedOn[a] = L} = {L} \cup Orphans(L)
    BY <1>0
  <2>2. \E g \in [{L} \cup {a \in Accepts : waiting[a] /\ AcceptedOn[a] = L} -> S!States] :
          /\ \A j \in {L} \cup {a \in Accepts : waiting[a] /\ AcceptedOn[a] = L} : g[j] \in S!LetGo(j)
          /\ AbsSt' = [j \in Links |-> IF j \in {L} \cup {a \in Accepts : waiting[a] /\ AcceptedOn[a] = L} THEN g[j] ELSE AbsSt[j]]
    BY <1>6, <2>1
  <2>3. \E rf \in SUBSET ({L} \cup {a \in Accepts : waiting[a] /\ AcceptedOn[a] = L}) :
          refusedFull' = [j \in Links |-> IF j \in rf THEN FALSE ELSE refusedFull[j]]
    <3> WITNESS {L} \cup {a \in Accepts : waiting[a] /\ AcceptedOn[a] = L} \in SUBSET ({L} \cup {a \in Accepts : waiting[a] /\ AcceptedOn[a] = L})
    <3>. QED
      BY <1>8, <2>1
  <2>4. \E dz \in SUBSET ({L} \cup {a \in Accepts : waiting[a] /\ AcceptedOn[a] = L}) :
          AbsDrainOwed' = [j \in Links |-> IF j \in dz THEN FALSE ELSE AbsDrainOwed[j]]
    BY <1>7, <2>1
  <2>5. /\ waiting' = [j \in Links |-> IF j \in {L} \cup {a \in Accepts : waiting[a] /\ AcceptedOn[a] = L} THEN FALSE ELSE waiting[j]]
        /\ \A j \in {L} \cup {a \in Accepts : waiting[a] /\ AcceptedOn[a] = L} : AbsSt[j] \in {"opening", "up", "gone"}
        /\ AbsSt[L] \in {"opening", "up", "gone"} /\ ~waiting[L]
    BY <1>8, <2>1
  <2>6. /\ AbsCall' = AbsCall /\ openCalled' = openCalled /\ AbsCloseCalled' = AbsCloseCalled
        /\ wanted' = wanted /\ taken' = taken /\ offEnd' = offEnd /\ blockedAns' = blockedAns
        /\ writableSince' = writableSince /\ fatal' = fatal /\ handed' = handed /\ read' = read
        /\ given' = given
    BY <1>5 DEF Release
  <2>. QED
    BY <2>2, <2>3, <2>4, <2>5, <2>6 DEF S!Release
<1>. QED
  BY <1>9 DEF S!Next
====
