---- MODULE AppTransportRefStepCoopBeginSend ----
(***************************************************************************)
(* CoopBeginSend keeps RefInv, and is a step of the promise or leaves its  *)
(* mapped state as it was.                                                 *)
(* Each SMT obligation is bounded by a deterministic z3 rlimit budget,     *)
(* USE SMTT("r10") below (30,000,000), never by a wall-clock timeout.      *)
(***************************************************************************)
EXTENDS AppTransportProofBase

USE SMTT("r10")

THEOREM RefInvStepCoopBeginSend == ASSUME IndInv, RefInv, NEW w \in Writers, CoopBeginSend(w) PROVE RefInv'
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1> DEFINE t == tk[w]
            ll == t.l
<1>0. /\ t.ph = "lent" /\ ll \in Links /\ Lends(w, ll) /\ ~sending[ll] /\ t.ans = "none"
      /\ t.k = 0 /\ t.n >= 1 /\ m[ll] = "Open" /\ MayCall(ll) /\ t \in Ticket
  BY DEF CoopBeginSend, G1, G12, Lends, TypeOK, TV22
<1>q. \A v \in Writers : tk'[v] = IF v = w THEN [t EXCEPT !.ph = "out", !.seen = writables[ll]]
                                  ELSE tk[v]
  BY DEF CoopBeginSend, TypeOK, TV22
<1>r. \A v \in Writers, i \in Links : OnLink(v, i)' <=> (IF v = w THEN i = ll ELSE OnLink(v, i))
  BY <1>q, <1>0 DEF OnLink, Ticket
<1>s. \A i \in Links : SendHeld(i)' <=> (i = ll \/ SendHeld(i))
  BY <1>r, <1>0 DEF SendHeld, OnLink
<1>t. \A i \in Links : (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)' <=> (i = ll \/ (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i))
  BY <1>q, <1>0 DEF Ticket
<1>u. \A i \in Links : /\ ProgramBusy(i)' <=> (i = ll \/ ProgramBusy(i))
                       /\ Busy(i)' <=> (i = ll \/ Busy(i))
                       /\ HostHolds(i)' <=> HostHolds(i)
  BY <1>s, <1>t DEF CoopBeginSend, ProgramBusy, Busy, HostHolds
<1>v. ~SendHeld(ll)
  BY <1>0 DEF LinkInv, L8
<1>x. \A v \in Writers, i \in Links : Lends(v, i)' <=> Lends(v, i)
  BY <1>q, <1>0 DEF Lends, Ticket
<1>1. ASSUME NEW j \in Links PROVE R1(j)'
  BY <1>0, <1>x, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF CoopBeginSend, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>2. ASSUME NEW j \in Links PROVE R2(j)'
  BY <1>s DEF CoopBeginSend, R2, RefInv, TypeOK, TV1, TV30
<1>3. ASSUME NEW j \in Links PROVE R3(j)'
  BY <1>0, <1>x, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF CoopBeginSend, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>4. ASSUME NEW j \in Links PROVE R4(j)'
  BY <1>0, <1>x, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF CoopBeginSend, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>5. ASSUME NEW j \in Links PROVE R5(j)'
  BY <1>0, <1>x, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF CoopBeginSend, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>6. ASSUME NEW j \in Links PROVE R6(j)'
  BY <1>0, <1>x, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF CoopBeginSend, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6 DEF RefInv


THEOREM RefStepCoopBeginSend == ASSUME IndInv, RefInv, NEW w \in Writers, CoopBeginSend(w) PROVE [S!Next]_S!vars
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1> DEFINE t == tk[w]
            ll == t.l
<1>0. /\ t.ph = "lent" /\ ll \in Links /\ Lends(w, ll) /\ ~sending[ll] /\ t.ans = "none"
      /\ t.k = 0 /\ t.n >= 1 /\ m[ll] = "Open" /\ MayCall(ll) /\ t \in Ticket
  BY DEF CoopBeginSend, G1, G12, Lends, TypeOK, TV22
<1>q. \A v \in Writers : tk'[v] = IF v = w THEN [t EXCEPT !.ph = "out", !.seen = writables[ll]]
                                  ELSE tk[v]
  BY DEF CoopBeginSend, TypeOK, TV22
<1>r. \A v \in Writers, i \in Links : OnLink(v, i)' <=> (IF v = w THEN i = ll ELSE OnLink(v, i))
  BY <1>q, <1>0 DEF OnLink, Ticket
<1>s. \A i \in Links : SendHeld(i)' <=> (i = ll \/ SendHeld(i))
  BY <1>r, <1>0 DEF SendHeld, OnLink
<1>t. \A i \in Links : (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)' <=> (i = ll \/ (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i))
  BY <1>q, <1>0 DEF Ticket
<1>u. \A i \in Links : /\ ProgramBusy(i)' <=> (i = ll \/ ProgramBusy(i))
                       /\ Busy(i)' <=> (i = ll \/ Busy(i))
                       /\ HostHolds(i)' <=> HostHolds(i)
  BY <1>s, <1>t DEF CoopBeginSend, ProgramBusy, Busy, HostHolds
<1>v. ~SendHeld(ll)
  BY <1>0 DEF LinkInv, L8
<1>x. \A v \in Writers, i \in Links : Lends(v, i)' <=> Lends(v, i)
  BY <1>q, <1>0 DEF Lends, Ticket
<1>b. PICK L \in Links : L = ll
  BY <1>0
<1>h. /\ ~\E v \in Writers : tk[v].ph = "heard" /\ tk[v].l = L
      /\ tk[w].s = off[L] /\ off[L] + tk[w].n <= wanted[L] /\ tk[w].n \in Nat \ {0}
      /\ offEnd' = [offEnd EXCEPT ![L] = tk[w].s + tk[w].n]
  BY <1>b, <1>0 DEF CoopBeginSend, G10, Lends, LinkInv, L41, TypeOK, TV22, Ticket
<1>1. /\ StOf(L) = "up" /\ CallOf(L) = "none" /\ StOf(L)' = StOf(L) /\ CallOf(L)' = "send"
  /\ DrainOwedOf(L)' = DrainOwedOf(L) /\ off[L] = taken[L] /\ ~fatal[L]
  /\ ~(blockedAns[L] /\ ~writableSince[L])
  BY <1>b, <1>h, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF CoopBeginSend, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>2. \A j \in Links : j # L =>
      (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
  BY <1>b, <1>h, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF CoopBeginSend, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G8, IdleTicket
<1>3. AbsSt' = AbsSt
  BY <1>1, <1>2 DEF AbsSt
<1>4. AbsCall' = [AbsCall EXCEPT ![L] = "send"]
  BY <1>1, <1>2 DEF AbsCall
<1>5. AbsDrainOwed' = AbsDrainOwed
  BY <1>1, <1>2 DEF AbsDrainOwed
<1>6. AbsCloseCalled' = AbsCloseCalled
  BY <1>b, <1>h, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF CoopBeginSend, AbsCloseCalled
<1>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
  /\ AbsDrainOwed[L] = DrainOwedOf(L)
  BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
<1>w. tk[w].n \in 1..(wanted[L] - taken[L]) /\ offEnd' = [offEnd EXCEPT ![L] = taken[L] + tk[w].n]
  BY <1>1, <1>h DEF TypeOK, TV19, TV20, TV23
<1>8. S!SendBegin(L)
  <2>1. \E n \in 1..(wanted[L] - taken[L]) : offEnd' = [offEnd EXCEPT ![L] = taken[L] + n]
    BY <1>w
  <2>2. /\ AbsSt[L] = "up" /\ AbsCall[L] = "none" /\ ~fatal[L] /\ ~(blockedAns[L] /\ ~writableSince[L])
        /\ L \notin Listeners
    BY <1>1, <1>7, <1>b DEF CoopBeginSend
  <2>3. /\ writableSince' = [writableSince EXCEPT ![L] = FALSE]
        /\ blockedAns' = [blockedAns EXCEPT ![L] = FALSE]
        /\ openCalled' = openCalled /\ wanted' = wanted /\ taken' = taken /\ fatal' = fatal
        /\ handed' = handed /\ read' = read /\ given' = given /\ refusedFull' = refusedFull
        /\ waiting' = waiting
    BY <1>b DEF CoopBeginSend
  <2>. QED
    BY <2>1, <2>2, <2>3, <1>3, <1>4, <1>5, <1>6 DEF S!SendBegin
<1>. QED
  BY <1>8 DEF S!Next
====
