---- MODULE AppTransportRefStepBeginSend ----
(***************************************************************************)
(* BeginSend keeps RefInv, and is a step of the promise or leaves its       *)
(* mapped state as it was.                                                 *)
(***************************************************************************)
EXTENDS AppTransportProofBase

THEOREM RefInvStepBeginSend == ASSUME IndInv, RefInv, NEW w \in Writers, NEW l \in Links, BeginSend(w, l) PROVE RefInv'
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1>0. tk[w] = IdleTicket /\ ~sending[l]
  BY DEF BeginSend, G2
<1>p. PICK n \in 1..(wanted[l] - off[l]) :
        /\ tk' = [tk EXCEPT ![w] = [ph |-> "out", l |-> l, seen |-> writables[l], n |-> n,
                                     ans |-> "none", k |-> 0]]
        /\ offEnd' = [offEnd EXCEPT ![l] = off[l] + n]
  BY DEF BeginSend
<1>q. \A v \in Writers : tk'[v] = IF v = w THEN [ph |-> "out", l |-> l, seen |-> writables[l],
                                                  n |-> n, ans |-> "none", k |-> 0]
                                  ELSE tk[v]
  BY <1>p DEF TypeOK, TV22
<1>r. \A v \in Writers, i \in Links : OnLink(v, i)' <=> (IF v = w THEN i = l ELSE OnLink(v, i))
  BY <1>q DEF OnLink
<1>s. \A i \in Links : SendHeld(i)' <=> (i = l \/ SendHeld(i))
  BY <1>r, <1>0, Assumptions DEF SendHeld, OnLink, IdleTicket
<1>t. \A i \in Links : (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)' <=> (i = l \/ (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i))
  BY <1>q, <1>0 DEF IdleTicket
<1>u. \A i \in Links : /\ ProgramBusy(i)' <=> (i = l \/ ProgramBusy(i))
                       /\ Busy(i)' <=> (i = l \/ Busy(i))
                       /\ HostHolds(i)' <=> HostHolds(i)
  BY <1>s, <1>t DEF BeginSend, ProgramBusy, Busy, HostHolds
<1>v. ~SendHeld(l)
  BY <1>0 DEF LinkInv, L8
<1>1. ASSUME NEW j \in Links PROVE R1(j)'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named
<1>2. ASSUME NEW j \in Links PROVE R2(j)'
  BY <1>s DEF BeginSend, R2, RefInv, TypeOK, TV1, TV30
<1>3. ASSUME NEW j \in Links PROVE R3(j)'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named
<1>4. ASSUME NEW j \in Links PROVE R4(j)'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named
<1>5. ASSUME NEW j \in Links PROVE R5(j)'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named
<1>6. ASSUME NEW j \in Links PROVE R6(j)'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6 DEF RefInv

THEOREM RefStepBeginSend == ASSUME IndInv, RefInv, NEW w \in Writers, NEW l \in Links, BeginSend(w, l) PROVE [S!Next]_S!vars
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1>0. tk[w] = IdleTicket /\ ~sending[l]
  BY DEF BeginSend, G2
<1>p. PICK n \in 1..(wanted[l] - off[l]) :
        /\ tk' = [tk EXCEPT ![w] = [ph |-> "out", l |-> l, seen |-> writables[l], n |-> n,
                                     ans |-> "none", k |-> 0]]
        /\ offEnd' = [offEnd EXCEPT ![l] = off[l] + n]
  BY DEF BeginSend
<1>q. \A v \in Writers : tk'[v] = IF v = w THEN [ph |-> "out", l |-> l, seen |-> writables[l],
                                                  n |-> n, ans |-> "none", k |-> 0]
                                  ELSE tk[v]
  BY <1>p DEF TypeOK, TV22
<1>r. \A v \in Writers, i \in Links : OnLink(v, i)' <=> (IF v = w THEN i = l ELSE OnLink(v, i))
  BY <1>q DEF OnLink
<1>s. \A i \in Links : SendHeld(i)' <=> (i = l \/ SendHeld(i))
  BY <1>r, <1>0, Assumptions DEF SendHeld, OnLink, IdleTicket
<1>t. \A i \in Links : (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)' <=> (i = l \/ (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i))
  BY <1>q, <1>0 DEF IdleTicket
<1>u. \A i \in Links : /\ ProgramBusy(i)' <=> (i = l \/ ProgramBusy(i))
                       /\ Busy(i)' <=> (i = l \/ Busy(i))
                       /\ HostHolds(i)' <=> HostHolds(i)
  BY <1>s, <1>t DEF BeginSend, ProgramBusy, Busy, HostHolds
<1>v. ~SendHeld(l)
  BY <1>0 DEF LinkInv, L8
<1>b. PICK L \in Links : L = l
  OBVIOUS
<1>1. /\ StOf(L) = "up" /\ CallOf(L) = "none" /\ StOf(L)' = StOf(L) /\ CallOf(L)' = "send"
  /\ DrainOwedOf(L)' = DrainOwedOf(L) /\ off[L] = taken[L] /\ ~fatal[L]
  /\ ~(blockedAns[L] /\ ~writableSince[L])
  BY <1>b, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named
<1>2. \A j \in Links : j # L =>
      (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
  BY <1>b, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, G1, G2, G8, IdleTicket
<1>3. AbsSt' = AbsSt
  BY <1>1, <1>2 DEF AbsSt
<1>4. AbsCall' = [AbsCall EXCEPT ![L] = "send"]
  BY <1>1, <1>2 DEF AbsCall
<1>5. AbsDrainOwed' = AbsDrainOwed
  BY <1>1, <1>2 DEF AbsDrainOwed
<1>6. AbsCloseCalled' = AbsCloseCalled
  BY <1>b, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, AbsCloseCalled
<1>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
  /\ AbsDrainOwed[L] = DrainOwedOf(L)
  BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
<1>8. S!SendBegin(L)
  BY <1>b, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>1, <1>3, <1>4, <1>5, <1>6, <1>7 DEF BeginSend, S!SendBegin
<1>. QED
  BY <1>8 DEF S!Next
====
