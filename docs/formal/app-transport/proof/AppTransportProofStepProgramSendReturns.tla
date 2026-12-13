---- MODULE AppTransportProofStepProgramSendReturns ----
(***************************************************************************)
(* IndInv is kept by ProgramSendReturns.                                    *)
(* Each SMT obligation is bounded by a deterministic z3 rlimit budget,     *)
(* USE SMTT("r10") below (30,000,000), never by a wall-clock timeout.      *)
(***************************************************************************)
EXTENDS AppTransportProofBase

USE SMTT("r10")

THEOREM StepProgramSendReturns == ASSUME IndInv, NEW w \in Writers, ProgramSendReturns(w) PROVE IndInv'
<1> USE Assumptions DEF PartsIn, IndInv, IndRest
<1> DEFINE t == tk[w]
            ll == t.l
<1>0. t.ph = "out" /\ ll \in Links /\ OnLink(w, ll) /\ t.ans = "none" /\ t.k = 0 /\ t.n >= 1
  BY DEF ProgramSendReturns, G1, G5, OnLink
<1>q. /\ \A v \in Writers \ {w} : tk'[v] = tk[v]
      /\ tk'[w].ph = "back" /\ tk'[w].l = ll /\ tk'[w].n = t.n /\ tk'[w].seen = t.seen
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
<1>1. TV1'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV1, TypeOK
<1>2. TV2'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV2, TypeOK
<1>3. TV3'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV3, TypeOK
<1>4. TV4'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV4, TypeOK
<1>5. TV5'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV5, TypeOK
<1>6. TV6'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV6, TypeOK
<1>7. TV7'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV7, TypeOK
<1>8. TV8'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV8, TypeOK
<1>9. TV9'
  <2>1. calls \in [Links -> Nat] /\ calls[ll] = 1
    BY <1>v DEF TypeOK, TV9
  <2>2. calls' = [calls EXCEPT ![ll] = @ - 1]
    BY DEF ProgramSendReturns
  <2>. QED
    BY <2>1, <2>2, <1>0 DEF TV9
<1>10. TV10'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV10, TypeOK
<1>11. TV11'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV11, TypeOK
<1>12. TV12'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV12, TypeOK
<1>13. TV13'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV13, TypeOK
<1>14. TV14'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV14, TypeOK
<1>15. TV15'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV15, TypeOK
<1>16. TV16'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV16, TypeOK
<1>17. TV17'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV17, TypeOK
<1>18. TV18'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV18, TypeOK
<1>19. TV19'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV19, TypeOK
<1>20. TV20'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV20, TypeOK
<1>21. TV21'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV21, TypeOK
<1>22. TV22'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV22, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>23. TV23'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV23, TypeOK
<1>24. TV24'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV24, TypeOK
<1>25. TV25'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV25, TypeOK
<1>26. TV26'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV26, TypeOK
<1>27. TV27'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV27, TypeOK
<1>28. TV28'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV28, TypeOK
<1>29. TV29'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV29, TypeOK
<1>30. TV30'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV30, TypeOK
<1>31. TV31'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV31, TypeOK
<1>32. TV32'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV32, TypeOK
<1>33. TV33'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV33, TypeOK
<1>34. TV34'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV34, TypeOK
<1>35. TV35'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, TV35, TypeOK
<1>tv36. TV36'
  BY DEF ProgramSendReturns, TV36, TypeOK
<1>tv37. TV37'
  BY DEF ProgramSendReturns, TV37, TypeOK
<1>36. G1'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF G1, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, Ticket, Answers, Machine, Gone, Ended, EndOf, IdleTicket, OnLink
<1>37. G2'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF G2, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, Ticket, Answers, Machine, Gone, Ended, EndOf, IdleTicket, OnLink
<1>38. G3'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, G3, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>39. G4'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF G4, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, Ticket, Answers, Machine, Gone, Ended, EndOf, IdleTicket, OnLink
<1>40. G5'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF G5, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, Ticket, Answers, Machine, Gone, Ended, EndOf, IdleTicket, OnLink
<1>41. G6'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF G6, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, Ticket, Answers, Machine, Gone, Ended, EndOf, IdleTicket, OnLink
<1>42. G7'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF G7, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, Ticket, Answers, Machine, Gone, Ended, EndOf, IdleTicket, OnLink
<1>43. G8'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>g9. G9'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, G9, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>g10. G10'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, G10, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>g11. G11'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, G11, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>g12. G12'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
  <2>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
    OBVIOUS
  <2>1. L1(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L1, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>2. L2(j)'
    <3>1. calls \in [Links -> Nat] /\ calls[ll] = 1 /\ calls' = [calls EXCEPT ![ll] = @ - 1]
      BY <1>v DEF TypeOK, TV9, ProgramSendReturns
    <3>2. CASE j = ll
      BY <3>1, <3>2, <1>u, <1>0 DEF L2
    <3>3. CASE j # ll
      BY <3>1, <3>3, <1>u, <2>0 DEF L2, LinkInv
    <3>. QED
      BY <3>2, <3>3
  <2>3. L3(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L3, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>4. L4(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L4, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>5. L5(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L5, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>6. L6(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>7. L7(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>8. L8(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>9. L9(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>10. L10(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>11. L11(j)'
    <3>1. UNCHANGED <<offEnd, off, wanted>>
      BY DEF ProgramSendReturns
    <3>2. \A v \in Writers : OnLink(v, j) /\ v # w => j # ll /\ tk'[v] = tk[v]
      BY <1>q, <1>0 DEF G3
    <3>3. OnLink(w, j) => j = ll
      BY <1>0 DEF OnLink
    <3>4. taken[ll] = off[ll] + t.k /\ t.k = 0 /\ offEnd[ll] = off[ll] + t.n
          /\ off[ll] + t.n <= wanted[ll]
      BY <1>0, <2>0 DEF LinkInv, L11
    <3>5. taken'[ll] = taken[ll] + tk'[w].k /\ \A i \in Links \ {ll} : taken'[i] = taken[i]
      BY <1>w, <1>0, <1>q DEF TypeOK, TV23
    <3>6. ASSUME NEW v \in Writers, OnLink(v, j)'
          PROVE /\ offEnd'[j] = off'[j] + tk'[v].n
                /\ off'[j] + tk'[v].n <= wanted'[j]
                /\ taken'[j] = off'[j] + tk'[v].k
      <4>1. OnLink(v, j)
        BY <3>6, <1>r
      <4>2. CASE v = w
        <5>1. j = ll
          BY <4>1, <4>2, <3>3
        <5>2. offEnd'[j] = offEnd[ll] /\ off'[j] = off[ll] /\ wanted'[j] = wanted[ll]
          BY <5>1, <3>1
        <5>3. tk'[v].n = t.n
          BY <4>2, <1>q
        <5>4. taken'[j] = off[ll] + tk'[v].k
          <6>1. off[ll] \in Nat /\ tk'[w].k \in Nat /\ t.k \in Nat
            BY <1>q, <1>0, Assumptions DEF TypeOK, TV20, TV22, Ticket
          <6>. QED
            BY <6>1, <5>1, <4>2, <3>4, <3>5
        <5>. QED
          BY <5>2, <5>3, <5>4, <3>4
      <4>3. CASE v # w
        <5>1. j # ll /\ tk'[v] = tk[v]
          BY <4>1, <4>3, <3>2
        <5>2. taken'[j] = taken[j]
          BY <5>1, <3>5
        <5>3. offEnd[j] = off[j] + tk[v].n /\ off[j] + tk[v].n <= wanted[j] /\ taken[j] = off[j] + tk[v].k
          BY <4>1, <2>0 DEF LinkInv, L11
        <5>. QED
          BY <5>1, <5>2, <5>3, <3>1
      <4>. QED
        BY <4>2, <4>3
    <3>. QED
      BY <3>6 DEF L11
  <2>12. L12(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>13. L13(j)'
    BY <2>0, <1>0, <1>q, <1>s DEF ProgramSendReturns, L13, LinkInv, TypeOK, TV1, TV20, TV22, TV23, Ticket, SendHeld, OnLink
  <2>14. L14(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>15. L15(j)'
    <3>1. /\ m' = m /\ UNCHANGED <<off, offEnd, handed, given, read, refusedFull, waitsDrained, drainDue>>
      BY DEF ProgramSendReturns
    <3>2. CASE j = ll
      <4>1. m[ll] \notin {"None", "Opening"}
        BY <1>v, <1>0, <2>0 DEF LinkInv, L15
      <4>. QED
        BY <4>1, <3>1, <3>2 DEF L15
    <3>3. CASE j # ll
      <4>1. /\ taken'[j] = taken[j] /\ fatal'[j] = fatal[j] /\ blocks'[j] = blocks[j]
            /\ owesWritable'[j] = owesWritable[j] /\ blockedAns'[j] = blockedAns[j]
        BY <3>3, <1>0 DEF ProgramSendReturns, TypeOK, TV23, TV30, TV24, TV25, TV28
      <4>. QED
        BY <4>1, <3>1, <1>s, <2>0 DEF L15, LinkInv
    <3>. QED
      BY <3>2, <3>3
  <2>16. L16(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L16, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>17. L17(j)'
    <3>1. UNCHANGED sinceBegin
      BY DEF ProgramSendReturns
    <3>2. \A v \in Writers : OnLink(v, j) /\ v # w => tk'[v] = tk[v]
      BY <1>q
    <3>3. \A i \in Links : owesWritable[i] => owesWritable'[i]
      BY <1>w, <1>0 DEF TypeOK, TV25
    <3>4. tk'[w].ans = "block" => owesWritable'[ll]
      BY <1>w, <1>0 DEF TypeOK, TV25
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <1>r, <1>0, <2>0 DEF L17, LinkInv, OnLink
  <2>18. L18(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L18, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>19. L19(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L19, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>20. L20(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L20, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>21. L21(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>22. L22(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>23. L23(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>24. L24(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L24, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>25. L25(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L25, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>26. L26(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L26, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>27. L27(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L27, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>28. L28(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L28, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>29. L29(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L29, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>30. L30(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L30, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>31. L31(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>32. L32(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L32, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>33. L33(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>34. L34(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>35. L35(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>36. L36(j)'
    BY <2>0 , <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>w DEF ProgramSendReturns, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>37. L37(j)'
    BY <2>0 DEF ProgramSendReturns, L37, LinkInv, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>38. L38(j)'
    BY <2>0 DEF ProgramSendReturns, L38, LinkInv, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>39. L39(j)'
    BY <2>0 DEF ProgramSendReturns, L39, LinkInv, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>40. L40(j)'
      <3>0. L40(j)
        BY <2>0 DEF LinkInv
      <3>1. \A v \in Writers : Lends(v, j)' <=> Lends(v, j)
        BY <1>q, <1>0 DEF Lends
      <3>. QED
        BY <3>0, <3>1 DEF ProgramSendReturns, L40
  <2>41. L41(j)'
    BY <2>0 DEF ProgramSendReturns, L41, LinkInv, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>42. L42(j)'
      <3>0. L42(j)
        BY <2>0 DEF LinkInv
      <3>1. \A v \in Writers : tk'[v].ph = "heard" => v # w /\ tk'[v] = tk[v]
        BY <1>q
      <3>2. \A v \in Writers : v # w /\ tk[v].ph = "heard" => tk[v].l # ll
        BY <1>0 DEF G10, Lends
      <3>3. j # ll => taken'[j] = taken[j]
        BY <1>w, <1>0 DEF TypeOK, TV23
      <3>4. offEnd' = offEnd /\ off' = off
        BY DEF ProgramSendReturns
      <3>. QED
        BY <3>0, <3>1, <3>2, <3>3, <3>4 DEF L42
  <2>43. L43(j)'
    BY <2>0 DEF ProgramSendReturns, L43, LinkInv, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43 DEF LinkInv
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6, <1>7, <1>8, <1>9, <1>10, <1>11, <1>12, <1>13, <1>14, <1>15, <1>16, <1>17, <1>18, <1>19, <1>20, <1>21, <1>22, <1>23, <1>24, <1>25, <1>26, <1>27, <1>28, <1>29, <1>30, <1>31, <1>32, <1>33, <1>34, <1>35, <1>36, <1>37, <1>38, <1>39, <1>40, <1>41, <1>42, <1>43, <1>44, <1>tv36, <1>tv37, <1>g9, <1>g10, <1>g11, <1>g12 DEF IndInv, IndRest, TypeOK
====
