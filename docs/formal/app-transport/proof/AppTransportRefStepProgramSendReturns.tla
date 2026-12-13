---- MODULE AppTransportRefStepProgramSendReturns ----
(***************************************************************************)
(* ProgramSendReturns keeps RefInv, and is a step of the promise or leaves its *)
(* mapped state as it was.                                                 *)
(* Each SMT obligation is bounded by a deterministic z3 rlimit budget,     *)
(* USE SMTT("r10") below (30,000,000), never by a wall-clock timeout.      *)
(***************************************************************************)
EXTENDS AppTransportProofBase

USE SMTT("r10")

THEOREM RefInvStepProgramSendReturns == ASSUME IndInv, RefInv, NEW w \in Writers, ProgramSendReturns(w) PROVE RefInv'
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1> DEFINE t == tk[w]
            ll == t.l
<1>0. t.ph = "out" /\ ll \in Links /\ OnLink(w, ll) /\ t.ans = "none" /\ t.k = 0 /\ t.n >= 1
  BY DEF ProgramSendReturns, G1, G5, OnLink
<1>q. /\ \A v \in Writers \ {w} : tk'[v] = tk[v]
      /\ tk'[w].ph = "back" /\ tk'[w].l = ll /\ tk'[w].n = t.n /\ tk'[w].seen = t.seen
      /\ tk'[w].s = t.s
      /\ tk' \in [Writers -> Ticket]
  BY DEF ProgramSendReturns, TypeOK, TV22, Ticket, Answers
<1>r. \A v \in Writers, i \in Links : OnLink(v, i)' <=> OnLink(v, i)
  BY <1>q, <1>0 DEF OnLink
<1>s. \A i \in Links : SendHeld(i)' <=> SendHeld(i)
  BY <1>r DEF SendHeld
<1>t. \A i \in Links : (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)' <=> (i # ll /\ (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i))
  BY <1>q, <1>0 DEF G3, OnLink
<1>u. \A i \in Links : /\ ProgramBusy(i)' <=> (i # ll /\ ProgramBusy(i))
                       /\ Busy(i)' <=> Busy(i)
                       /\ HostHolds(i)' <=> HostHolds(i)
  BY <1>s, <1>t, <1>0 DEF ProgramSendReturns, ProgramBusy, Busy, HostHolds, LinkInv, L3, L5, SendHeld
<1>v. SendHeld(ll) /\ ~HostHolds(ll) /\ ~closeOut[ll] /\ ~drainOut[ll] /\ ~openOut[ll]
      /\ calls[ll] = 1
  BY <1>0 DEF SendHeld, LinkInv, L2, L3, L5, ProgramBusy
<1>w. \/ \E k \in 1..t.n : /\ tk'[w].ans = "took" /\ tk'[w].k = k
                           /\ taken' = [taken EXCEPT ![ll] = @ + k]
                           /\ owesWritable' = owesWritable
      \/ /\ tk'[w].ans = "block" /\ tk'[w].k = 0 /\ taken' = taken
         /\ owesWritable' = [owesWritable EXCEPT ![ll] = TRUE]
      \/ /\ tk'[w].ans \in {"closed", "failed"} /\ tk'[w].k = 0 /\ taken' = taken
         /\ owesWritable' = owesWritable
  BY <1>0 DEF ProgramSendReturns, TypeOK, TV22, Ticket
<1>b. PICK L \in Links : L = ll
  BY <1>0
<1>d. (\E k \in 1..tk[w].n : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "took", !.k = k]] /\ taken' = [taken EXCEPT ![L] = @ + k] /\ fatal' = (IF L \in Datagram /\ k < tk[w].n THEN [fatal EXCEPT ![L] = TRUE] ELSE fatal) /\ UNCHANGED <<blocks, owesWritable, blockedAns>>) \/ (blocks[L] < MaxBlocks /\ tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "block"]] /\ blocks' = [blocks EXCEPT ![L] = @ + 1] /\ owesWritable' = [owesWritable EXCEPT ![L] = TRUE] /\ blockedAns' = [blockedAns EXCEPT ![L] = TRUE] /\ UNCHANGED <<taken, fatal>>) \/ (\E a \in {"closed", "failed"} : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = a]] /\ fatal' = [fatal EXCEPT ![L] = TRUE] /\ UNCHANGED <<taken, blocks, owesWritable, blockedAns>>)
  BY <1>b DEF ProgramSendReturns
<1>e. tk[w] \in Ticket /\ ~blockedAns[L] /\ ~(fatal[L] /\ m[L] \in {"Open", "Blocked"})
  BY <1>b, <1>0 DEF TV22, RefInv, R4, R6, LinkInv, L16, OnLink
<1>1. CASE (\E k \in 1..tk[w].n : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "took", !.k = k]] /\ taken' = [taken EXCEPT ![L] = @ + k] /\ fatal' = (IF L \in Datagram /\ k < tk[w].n THEN [fatal EXCEPT ![L] = TRUE] ELSE fatal) /\ UNCHANGED <<blocks, owesWritable, blockedAns>>)
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>b, <1>e, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>1 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>b, <1>e, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>1 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>b, <1>e, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>1 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    <3> SUFFICES ASSUME NEW v \in Writers, OnLink(v, j)',
                        ~(tk'[v].ph = "back" /\ tk'[v].ans = "block")
                 PROVE ~blockedAns'[j]
      BY DEF R4
    <3>1. CASE v = w
      <4>1. j = L /\ tk'[w] = [tk[w] EXCEPT !.ph = tk'[w].ph, !.ans = tk'[w].ans, !.k = tk'[w].k]
        BY <3>1, <1>0, <1>b, <1>e, <1>q, <1>r DEF OnLink, Ticket, TV22
      <4>2. tk'[w].ph = "back"
        BY <1>q
      <4>. QED
        BY <4>1, <4>2, <3>1, <1>1, <1>e DEF Ticket, TV28
    <3>2. CASE v # w
      <4>1. tk'[v] = tk[v] /\ OnLink(v, j)
        BY <3>2, <1>0, <1>b, <1>e, <1>q, <1>r DEF OnLink
      <4>2. j # L
        BY <4>1, <3>2, <1>0, <1>b DEF G3, OnLink
      <4>3. blockedAns'[j] = blockedAns[j]
        BY <4>2, <1>1 DEF TV28
      <4>. QED
        BY <4>1, <4>3, <3>2 DEF RefInv, R4
    <3>. QED
      BY <3>1, <3>2
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>b, <1>e, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>1 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    <3> SUFFICES ASSUME NEW v \in Writers, OnLink(v, j)', fatal'[j], m'[j] \in {"Open", "Blocked"}
                 PROVE /\ tk'[v].ph = "back"
                       /\ \/ tk'[v].ans \in {"closed", "failed"}
                          \/ tk'[v].ans = "took" /\ j \in Datagram /\ tk'[v].k < tk'[v].n
      BY DEF R6
    <3>0. m' = m
      BY DEF ProgramSendReturns
    <3>1. CASE v = w
      <4>1. j = L
        BY <3>1, <1>0, <1>b, <1>e, <1>q, <1>r DEF OnLink
      <4>2. ~fatal[L]
        BY <4>1, <3>0, <1>e
      <4>. QED
        <5>1. PICK k \in 1..tk[w].n : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "took", !.k = k]] /\ fatal' = (IF L \in Datagram /\ k < tk[w].n THEN [fatal EXCEPT ![L] = TRUE] ELSE fatal)
          BY <1>1
        <5>2. tk'[w].ans = "took" /\ tk'[w].k = k /\ tk'[w].n = tk[w].n /\ tk'[w].ph = "back"
          BY <5>1, <1>e DEF TV22, Ticket
        <5>3. L \in Datagram /\ k < tk[w].n
          BY <5>1, <4>1, <4>2 DEF TV30
        <5>. QED
          BY <5>2, <5>3, <4>1, <3>1
    <3>2. CASE v # w
      <4>1. tk'[v] = tk[v] /\ OnLink(v, j)
        BY <3>2, <1>0, <1>b, <1>e, <1>q, <1>r DEF OnLink
      <4>2. j # L
        BY <4>1, <3>2, <1>0, <1>b DEF G3, OnLink
      <4>3. fatal'[j] = fatal[j]
        BY <4>2, <1>1 DEF TV30
      <4>. QED
        BY <4>1, <4>3, <3>0, <3>2 DEF RefInv, R6
    <3>. QED
      BY <3>1, <3>2
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>2. CASE (blocks[L] < MaxBlocks /\ tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "block"]] /\ blocks' = [blocks EXCEPT ![L] = @ + 1] /\ owesWritable' = [owesWritable EXCEPT ![L] = TRUE] /\ blockedAns' = [blockedAns EXCEPT ![L] = TRUE] /\ UNCHANGED <<taken, fatal>>)
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>b, <1>e, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>2 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>b, <1>e, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>2 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>b, <1>e, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>2 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    <3> SUFFICES ASSUME NEW v \in Writers, OnLink(v, j)',
                        ~(tk'[v].ph = "back" /\ tk'[v].ans = "block")
                 PROVE ~blockedAns'[j]
      BY DEF R4
    <3>1. CASE v = w
      <4>1. j = L /\ tk'[w] = [tk[w] EXCEPT !.ph = tk'[w].ph, !.ans = tk'[w].ans, !.k = tk'[w].k]
        BY <3>1, <1>0, <1>b, <1>e, <1>q, <1>r DEF OnLink, Ticket, TV22
      <4>2. tk'[w].ph = "back"
        BY <1>q
      <4>. QED
        <5>1. tk'[w].ans = "block"
          BY <1>2, <1>e DEF TV22, Ticket
        <5>. QED
          BY <5>1, <4>1, <4>2, <3>1
    <3>2. CASE v # w
      <4>1. tk'[v] = tk[v] /\ OnLink(v, j)
        BY <3>2, <1>0, <1>b, <1>e, <1>q, <1>r DEF OnLink
      <4>2. j # L
        BY <4>1, <3>2, <1>0, <1>b DEF G3, OnLink
      <4>3. blockedAns'[j] = blockedAns[j]
        BY <4>2, <1>2 DEF TV28
      <4>. QED
        BY <4>1, <4>3, <3>2 DEF RefInv, R4
    <3>. QED
      BY <3>1, <3>2
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>b, <1>e, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>2 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    <3> SUFFICES ASSUME NEW v \in Writers, OnLink(v, j)', fatal'[j], m'[j] \in {"Open", "Blocked"}
                 PROVE /\ tk'[v].ph = "back"
                       /\ \/ tk'[v].ans \in {"closed", "failed"}
                          \/ tk'[v].ans = "took" /\ j \in Datagram /\ tk'[v].k < tk'[v].n
      BY DEF R6
    <3>0. m' = m
      BY DEF ProgramSendReturns
    <3>1. CASE v = w
      <4>1. j = L
        BY <3>1, <1>0, <1>b, <1>e, <1>q, <1>r DEF OnLink
      <4>2. ~fatal[L]
        BY <4>1, <3>0, <1>e
      <4>. QED
        BY <4>1, <4>2, <3>1, <1>2, <1>e DEF Ticket, TV30
    <3>2. CASE v # w
      <4>1. tk'[v] = tk[v] /\ OnLink(v, j)
        BY <3>2, <1>0, <1>b, <1>e, <1>q, <1>r DEF OnLink
      <4>2. j # L
        BY <4>1, <3>2, <1>0, <1>b DEF G3, OnLink
      <4>3. fatal'[j] = fatal[j]
        BY <4>2, <1>2 DEF TV30
      <4>. QED
        BY <4>1, <4>3, <3>0, <3>2 DEF RefInv, R6
    <3>. QED
      BY <3>1, <3>2
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>3. CASE (\E a \in {"closed", "failed"} : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = a]] /\ fatal' = [fatal EXCEPT ![L] = TRUE] /\ UNCHANGED <<taken, blocks, owesWritable, blockedAns>>)
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>b, <1>e, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>3 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    BY <1>b, <1>e, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>3 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>b, <1>e, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>3 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    <3> SUFFICES ASSUME NEW v \in Writers, OnLink(v, j)',
                        ~(tk'[v].ph = "back" /\ tk'[v].ans = "block")
                 PROVE ~blockedAns'[j]
      BY DEF R4
    <3>1. CASE v = w
      <4>1. j = L /\ tk'[w] = [tk[w] EXCEPT !.ph = tk'[w].ph, !.ans = tk'[w].ans, !.k = tk'[w].k]
        BY <3>1, <1>0, <1>b, <1>e, <1>q, <1>r DEF OnLink, Ticket, TV22
      <4>2. tk'[w].ph = "back"
        BY <1>q
      <4>. QED
        BY <4>1, <4>2, <3>1, <1>3, <1>e DEF Ticket, TV28
    <3>2. CASE v # w
      <4>1. tk'[v] = tk[v] /\ OnLink(v, j)
        BY <3>2, <1>0, <1>b, <1>e, <1>q, <1>r DEF OnLink
      <4>2. j # L
        BY <4>1, <3>2, <1>0, <1>b DEF G3, OnLink
      <4>3. blockedAns'[j] = blockedAns[j]
        BY <4>2, <1>3 DEF TV28
      <4>. QED
        BY <4>1, <4>3, <3>2 DEF RefInv, R4
    <3>. QED
      BY <3>1, <3>2
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    BY <1>b, <1>e, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>3 DEF ProgramSendReturns, Ticket, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    <3> SUFFICES ASSUME NEW v \in Writers, OnLink(v, j)', fatal'[j], m'[j] \in {"Open", "Blocked"}
                 PROVE /\ tk'[v].ph = "back"
                       /\ \/ tk'[v].ans \in {"closed", "failed"}
                          \/ tk'[v].ans = "took" /\ j \in Datagram /\ tk'[v].k < tk'[v].n
      BY DEF R6
    <3>0. m' = m
      BY DEF ProgramSendReturns
    <3>1. CASE v = w
      <4>1. j = L
        BY <3>1, <1>0, <1>b, <1>e, <1>q, <1>r DEF OnLink
      <4>2. ~fatal[L]
        BY <4>1, <3>0, <1>e
      <4>. QED
        <5>1. PICK a \in {"closed", "failed"} : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = a]]
          BY <1>3
        <5>2. tk'[w].ans = a /\ tk'[w].ph = "back"
          BY <5>1, <1>e DEF TV22, Ticket
        <5>. QED
          BY <5>2, <4>1, <3>1
    <3>2. CASE v # w
      <4>1. tk'[v] = tk[v] /\ OnLink(v, j)
        BY <3>2, <1>0, <1>b, <1>e, <1>q, <1>r DEF OnLink
      <4>2. j # L
        BY <4>1, <3>2, <1>0, <1>b DEF G3, OnLink
      <4>3. fatal'[j] = fatal[j]
        BY <4>2, <1>3 DEF TV30
      <4>. QED
        BY <4>1, <4>3, <3>0, <3>2 DEF RefInv, R6
    <3>. QED
      BY <3>1, <3>2
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>. QED
  BY <1>d, <1>1, <1>2, <1>3

THEOREM RefStepProgramSendReturns == ASSUME IndInv, RefInv, NEW w \in Writers, ProgramSendReturns(w) PROVE [S!Next]_S!vars
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1> DEFINE t == tk[w]
            ll == t.l
<1>0. t.ph = "out" /\ ll \in Links /\ OnLink(w, ll) /\ t.ans = "none" /\ t.k = 0 /\ t.n >= 1
  BY DEF ProgramSendReturns, G1, G5, OnLink
<1>q. /\ \A v \in Writers \ {w} : tk'[v] = tk[v]
      /\ tk'[w].ph = "back" /\ tk'[w].l = ll /\ tk'[w].n = t.n /\ tk'[w].seen = t.seen
      /\ tk'[w].s = t.s
      /\ tk' \in [Writers -> Ticket]
  BY DEF ProgramSendReturns, TypeOK, TV22, Ticket, Answers
<1>r. \A v \in Writers, i \in Links : OnLink(v, i)' <=> OnLink(v, i)
  BY <1>q, <1>0 DEF OnLink
<1>s. \A i \in Links : SendHeld(i)' <=> SendHeld(i)
  BY <1>r DEF SendHeld
<1>t. \A i \in Links : (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)' <=> (i # ll /\ (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i))
  BY <1>q, <1>0 DEF G3, OnLink
<1>u. \A i \in Links : /\ ProgramBusy(i)' <=> (i # ll /\ ProgramBusy(i))
                       /\ Busy(i)' <=> Busy(i)
                       /\ HostHolds(i)' <=> HostHolds(i)
  BY <1>s, <1>t, <1>0 DEF ProgramSendReturns, ProgramBusy, Busy, HostHolds, LinkInv, L3, L5, SendHeld
<1>v. SendHeld(ll) /\ ~HostHolds(ll) /\ ~closeOut[ll] /\ ~drainOut[ll] /\ ~openOut[ll]
      /\ calls[ll] = 1
  BY <1>0 DEF SendHeld, LinkInv, L2, L3, L5, ProgramBusy
<1>w. \/ \E k \in 1..t.n : /\ tk'[w].ans = "took" /\ tk'[w].k = k
                           /\ taken' = [taken EXCEPT ![ll] = @ + k]
                           /\ owesWritable' = owesWritable
      \/ /\ tk'[w].ans = "block" /\ tk'[w].k = 0 /\ taken' = taken
         /\ owesWritable' = [owesWritable EXCEPT ![ll] = TRUE]
      \/ /\ tk'[w].ans \in {"closed", "failed"} /\ tk'[w].k = 0 /\ taken' = taken
         /\ owesWritable' = owesWritable
  BY <1>0 DEF ProgramSendReturns, TypeOK, TV22, Ticket
<1>b. PICK L \in Links : L = ll
  BY <1>0
<1>d. (\E k \in 1..tk[w].n : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "took", !.k = k]] /\ taken' = [taken EXCEPT ![L] = @ + k] /\ fatal' = (IF L \in Datagram /\ k < tk[w].n THEN [fatal EXCEPT ![L] = TRUE] ELSE fatal) /\ UNCHANGED <<blocks, owesWritable, blockedAns>>) \/ (blocks[L] < MaxBlocks /\ tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "block"]] /\ blocks' = [blocks EXCEPT ![L] = @ + 1] /\ owesWritable' = [owesWritable EXCEPT ![L] = TRUE] /\ blockedAns' = [blockedAns EXCEPT ![L] = TRUE] /\ UNCHANGED <<taken, fatal>>) \/ (\E a \in {"closed", "failed"} : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = a]] /\ fatal' = [fatal EXCEPT ![L] = TRUE] /\ UNCHANGED <<taken, blocks, owesWritable, blockedAns>>)
  BY <1>b DEF ProgramSendReturns
<1>V1. CallOf(L) = "send"
  BY <1>b, <1>0, <1>v DEF CallOf, OnLink
<1>V2. CallOf(L)' = "none"
  BY <1>b, <1>t, <1>v DEF ProgramSendReturns, CallOf
<1>V3. DrainOwedOf(L)' = DrainOwedOf(L)
  BY DEF ProgramSendReturns, DrainOwedOf
<1>V4. (StOf(L)' = StOf(L) \/ (StOf(L) = "leaving" /\ StOf(L)' = "released"))
  BY <1>V1, <1>V2, <1>b, <1>v DEF ProgramSendReturns, StOf, HostHolds
<1>V5. offEnd[L] - taken[L] = tk[w].n /\ tk[w].n \in Nat \ {0} /\ tk[w] \in Ticket
  BY <1>b, <1>0 DEF LinkInv, L11, TV20, TV21, TV22, TV23, Ticket, OnLink
<1>1. CASE (\E k \in 1..tk[w].n : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "took", !.k = k]] /\ taken' = [taken EXCEPT ![L] = @ + k] /\ fatal' = (IF L \in Datagram /\ k < tk[w].n THEN [fatal EXCEPT ![L] = TRUE] ELSE fatal) /\ UNCHANGED <<blocks, owesWritable, blockedAns>>)
  <2>0. \E k \in 1..(offEnd[L] - taken[L]) :
           /\ taken' = [taken EXCEPT ![L] = @ + k]
           /\ fatal' = IF L \in Datagram /\ k < offEnd[L] - taken[L] THEN [fatal EXCEPT ![L] = TRUE]
                       ELSE fatal
           /\ UNCHANGED blockedAns
    BY <1>1, <1>V5
  <2>1. /\ CallOf(L) = "send" /\ CallOf(L)' = "none" /\ DrainOwedOf(L)' = DrainOwedOf(L)
    /\ (StOf(L)' = StOf(L) \/ (StOf(L) = "leaving" /\ StOf(L)' = "released"))
    /\ offEnd[L] - taken[L] = tk[w].n /\ tk[w].n \in Nat \ {0}
    BY <1>V1, <1>V2, <1>V3, <1>V4, <1>V5
  <2>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>b, <1>0, <1>t DEF ProgramSendReturns, StOf, CallOf, DrainOwedOf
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
    BY <1>b, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>1 DEF ProgramSendReturns, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. S!SendEnd(L)
    BY <1>b, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>1, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7, <2>0 DEF ProgramSendReturns, S!SendEnd
  <2>. QED
    BY <2>8 DEF S!Next
<1>2. CASE (blocks[L] < MaxBlocks /\ tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = "block"]] /\ blocks' = [blocks EXCEPT ![L] = @ + 1] /\ owesWritable' = [owesWritable EXCEPT ![L] = TRUE] /\ blockedAns' = [blockedAns EXCEPT ![L] = TRUE] /\ UNCHANGED <<taken, fatal>>)
  <2>1. /\ CallOf(L) = "send" /\ CallOf(L)' = "none" /\ DrainOwedOf(L)' = DrainOwedOf(L)
    /\ (StOf(L)' = StOf(L) \/ (StOf(L) = "leaving" /\ StOf(L)' = "released"))
    /\ offEnd[L] - taken[L] = tk[w].n /\ tk[w].n \in Nat \ {0}
    BY <1>V1, <1>V2, <1>V3, <1>V4, <1>V5
  <2>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>b, <1>0, <1>t DEF ProgramSendReturns, StOf, CallOf, DrainOwedOf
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
    BY <1>b, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>2 DEF ProgramSendReturns, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. S!SendEnd(L)
    BY <1>b, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>2, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF ProgramSendReturns, S!SendEnd
  <2>. QED
    BY <2>8 DEF S!Next
<1>3. CASE (\E a \in {"closed", "failed"} : tk' = [tk EXCEPT ![w] = [tk[w] EXCEPT !.ph = "back", !.ans = a]] /\ fatal' = [fatal EXCEPT ![L] = TRUE] /\ UNCHANGED <<taken, blocks, owesWritable, blockedAns>>)
  <2>1. /\ CallOf(L) = "send" /\ CallOf(L)' = "none" /\ DrainOwedOf(L)' = DrainOwedOf(L)
    /\ (StOf(L)' = StOf(L) \/ (StOf(L) = "leaving" /\ StOf(L)' = "released"))
    /\ offEnd[L] - taken[L] = tk[w].n /\ tk[w].n \in Nat \ {0}
    BY <1>V1, <1>V2, <1>V3, <1>V4, <1>V5
  <2>2. \A j \in Links : j # L =>
        (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>b, <1>0, <1>t DEF ProgramSendReturns, StOf, CallOf, DrainOwedOf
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
    BY <1>b, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>3 DEF ProgramSendReturns, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. S!SendEnd(L)
    BY <1>b, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w, <1>3, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF ProgramSendReturns, S!SendEnd
  <2>. QED
    BY <2>8 DEF S!Next
<1>. QED
  BY <1>d, <1>1, <1>2, <1>3
====
