---- MODULE AppTransportProofStepSendAnswered ----
(***************************************************************************)
(* IndInv is kept by SendAnswered.                                          *)
(* Each SMT obligation is bounded by a deterministic z3 rlimit budget,     *)
(* USE SMTT("r10") below (30,000,000), never by a wall-clock timeout.      *)
(***************************************************************************)
EXTENDS AppTransportProofBase

USE SMTT("r10")

THEOREM StepSendAnswered == ASSUME IndInv, NEW w \in Writers, SendAnswered(w) PROVE IndInv'
<1> USE Assumptions DEF PartsIn, IndInv, IndRest
<1> DEFINE t == tk[w]
            ll == t.l
<1>0. t.ph = "back" /\ ll \in Links /\ OnLink(w, ll) /\ t.ans # "none"
  BY DEF SendAnswered, G1, G4, OnLink
<1>p. tk' = [tk EXCEPT ![w] = IdleTicket]
  BY DEF SendAnswered
<1>q. \A v \in Writers : tk'[v] = IF v = w THEN IdleTicket ELSE tk[v]
  BY <1>p DEF TypeOK, TV22
<1>r. \A v \in Writers, i \in Links : OnLink(v, i)' <=> (v # w /\ OnLink(v, i))
  BY <1>q, Assumptions DEF OnLink, IdleTicket
<1>s. \A i \in Links : SendHeld(i)' <=> (i # ll /\ SendHeld(i))
  <2>1. \A v \in Writers : OnLink(v, ll) => v = w
    BY <1>0 DEF G3
  <2>2. \A i \in Links : (\E v \in Writers : v # w /\ OnLink(v, i))
                            <=> (i # ll /\ \E v \in Writers : OnLink(v, i))
    BY <2>1, <1>0 DEF OnLink
  <2>. QED
    BY <1>r, <2>2 DEF SendHeld
<1>t. \A i \in Links : (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)' <=> (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)
  BY <1>q, <1>0 DEF IdleTicket
<1>u. \A i \in Links : /\ ProgramBusy(i)' <=> ProgramBusy(i)
                       /\ Busy(i)' <=> (IF i = ll THEN openOut[i] \/ openAns[i] # "none"
                                                       \/ HostHolds(i) \/ closeOut[i] \/ drainOut[i]
                                        ELSE Busy(i))
                       /\ HostHolds(i)' <=> HostHolds(i)
  BY <1>s, <1>t DEF SendAnswered, ProgramBusy, Busy, HostHolds
<1>v. SendHeld(ll) /\ ~HostHolds(ll) /\ ~closeOut[ll] /\ ~drainOut[ll] /\ openAns[ll] = "none"
      /\ ~openOut[ll] /\ sending[ll] /\ tcalls[ll] = 1
  BY <1>0 DEF SendHeld, LinkInv, L1, L3, L4, L5, L8, Busy
<1>1. TV1'
  BY DEF SendAnswered, TypeOK, TV1, Machine
<1>2. TV2'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV2, TypeOK
<1>3. TV3'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV3, TypeOK
<1>4. TV4'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV4, TypeOK
<1>5. TV5'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV5, TypeOK
<1>6. TV6'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV6, TypeOK
<1>7. TV7'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV7, TypeOK
<1>8. TV8'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV8, TypeOK
<1>9. TV9'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV9, TypeOK
<1>10. TV10'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV10, TypeOK
<1>11. TV11'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV11, TypeOK
<1>12. TV12'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV12, TypeOK
<1>13. TV13'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV13, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>14. TV14'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV14, TypeOK
<1>15. TV15'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV15, TypeOK
<1>16. TV16'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV16, TypeOK
<1>17. TV17'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV17, TypeOK
<1>18. TV18'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV18, TypeOK
<1>19. TV19'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV19, TypeOK
<1>20. TV20'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV20, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>21. TV21'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV21, TypeOK
<1>22. TV22'
  <2>1. IdleTicket \in Ticket
    BY Assumptions DEF IdleTicket, Ticket, Answers
  <2>. QED
    BY <1>p, <2>1 DEF TypeOK, TV22
<1>23. TV23'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV23, TypeOK
<1>24. TV24'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV24, TypeOK
<1>25. TV25'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV25, TypeOK
<1>26. TV26'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV26, TypeOK
<1>27. TV27'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV27, TypeOK
<1>28. TV28'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV28, TypeOK
<1>29. TV29'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV29, TypeOK
<1>30. TV30'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV30, TypeOK
<1>31. TV31'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV31, TypeOK
<1>32. TV32'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV32, TypeOK
<1>33. TV33'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV33, TypeOK
<1>34. TV34'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV34, TypeOK
<1>35. TV35'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, TV35, TypeOK
<1>tv36. TV36'
  BY DEF SendAnswered, TV36, TypeOK
<1>tv37. TV37'
  BY DEF SendAnswered, TV37, TypeOK
<1>36. G1'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF G1, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, Ticket, Answers, Machine, Gone, Ended, EndOf, IdleTicket, OnLink
<1>37. G2'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, G2, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>38. G3'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, G3, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>39. G4'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF G4, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, Ticket, Answers, Machine, Gone, Ended, EndOf, IdleTicket, OnLink
<1>40. G5'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF G5, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, Ticket, Answers, Machine, Gone, Ended, EndOf, IdleTicket, OnLink
<1>41. G6'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF G6, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, Ticket, Answers, Machine, Gone, Ended, EndOf, IdleTicket, OnLink
<1>42. G7'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF G7, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, Ticket, Answers, Machine, Gone, Ended, EndOf, IdleTicket, OnLink
<1>43. G8'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>g9. G9'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, G9, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>g10. G10'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, G10, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>g11. G11'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, G11, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>g12. G12'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
  <2>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
    OBVIOUS
  <2>1. L1(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L1, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>2. L2(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L2, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>3. L3(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L3, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>4. L4(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L4, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>5. L5(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L5, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>6. L6(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>7. L7(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>8. L8(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>9. L9(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>10. L10(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>11. L11(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L11, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>12. L12(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>13. L13(j)'
    <3>0. L13(j) /\ L11(ll) /\ L33(ll)
      BY <2>0, <1>0 DEF LinkInv
    <3>1. taken' = taken
      BY DEF SendAnswered
    <3>2. CASE j # ll
      <4>1. off'[j] = off[j] /\ m'[j] = m[j]
        BY <3>2 DEF SendAnswered, TypeOK, TV1, TV20
      <4>2. (\E v \in Writers : tk[v].ph = "heard" /\ tk[v].l = j)'
              <=> (\E v \in Writers : tk[v].ph = "heard" /\ tk[v].l = j)
        BY <1>q, <1>0 DEF IdleTicket
      <4>. QED
        BY <3>0, <3>1, <4>1, <4>2, <1>s, <3>2 DEF L13
    <3>3. CASE j = ll
      <4>1. taken[ll] = off[ll] + t.k
        BY <3>0, <1>0 DEF L11
      <4>2. t.ans # "took" => t.k = 0
        BY <1>0 DEF G7
      <4>3. ~freed[ll]
        BY <3>0, <1>v DEF L33, Busy
      <4>4. CASE t.ans = "took" /\ m[ll] \notin Gone
        <5>1. off'[ll] = off[ll] + t.k
          BY <4>3, <4>4, <1>0 DEF SendAnswered, TypeOK, TV20
        <5>. QED
          BY <5>1, <4>1, <3>1, <3>3 DEF L13
      <4>5. CASE t.ans = "took" /\ m[ll] \in Gone
        <5>1. m[ll] \notin {"Opening", "Open", "Blocked"}
          BY <4>5 DEF Gone
        <5>2. m' = m
          BY <4>5, <5>1 DEF SendAnswered
        <5>. QED
          BY <5>1, <5>2, <3>3 DEF L13
      <4>6. CASE t.ans # "took"
        <5>1. off'[ll] = off[ll]
          BY <4>6 DEF SendAnswered
        <5>. QED
          BY <5>1, <4>1, <4>2, <4>6, <3>1, <3>3 DEF L13, TypeOK, TV20
      <4>. QED
        BY <4>4, <4>5, <4>6
    <3>. QED
      BY <3>2, <3>3
  <2>14. L14(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L14, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>15. L15(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L15, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>16. L16(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L16, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>17. L17(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L17, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>18. L18(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L18, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>19. L19(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L19, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>20. L20(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L20, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>21. L21(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>22. L22(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>23. L23(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>24. L24(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L24, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>25. L25(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L25, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>26. L26(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L26, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>27. L27(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L27, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>28. L28(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L28, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>29. L29(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L29, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>30. L30(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L30, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>31. L31(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>32. L32(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L32, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>33. L33(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>34. L34(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>35. L35(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>36. L36(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF SendAnswered, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>37. L37(j)'
    <3>0. L37(j)
      BY <2>0 DEF LinkInv
    <3>1. /\ waiting' = waiting /\ released' = released /\ closeDue' = closeDue
          /\ drainDue' = drainDue /\ wanted' = wanted /\ read' = read
          /\ closeCalls' = closeCalls
      BY DEF SendAnswered
    <3>2. waiting[j] => j # ll
      BY <3>0, <1>v DEF L37, Busy
    <3>3. j # ll => m'[j] = m[j]
      BY DEF SendAnswered, TypeOK, TV1
    <3>4. j # ll => freed'[j] = freed[j]
      BY DEF SendAnswered, TypeOK, TV3
    <3>5. j # ll => (Busy(j)' <=> Busy(j))
      BY <1>u
    <3>. QED
      BY <3>0, <3>1, <3>2, <3>3, <3>4, <3>5 DEF L37
  <2>38. L38(j)'
    BY <2>0 DEF SendAnswered, L38, LinkInv, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>39. L39(j)'
    BY <2>0 DEF SendAnswered, L39, LinkInv, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>40. L40(j)'
    BY <2>0 DEF SendAnswered, L40, LinkInv, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>41. L41(j)'
    <3>0. L41(j)
      BY <2>0 DEF LinkInv
    <3>1. \A v \in Writers : v # w /\ Lends(v, j) => j # ll
      BY <1>0 DEF G10, Lends
    <3>2. j # ll => off'[j] = off[j]
      BY DEF SendAnswered, TypeOK, TV20
    <3>3. wanted' = wanted
      BY DEF SendAnswered
    <3>. QED
      BY <3>0, <3>1, <3>2, <3>3, <1>q DEF L41, Lends, IdleTicket
  <2>42. L42(j)'
    BY <2>0 DEF SendAnswered, L42, LinkInv, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>43. L43(j)'
    BY <2>0 DEF SendAnswered, L43, LinkInv, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43 DEF LinkInv
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6, <1>7, <1>8, <1>9, <1>10, <1>11, <1>12, <1>13, <1>14, <1>15, <1>16, <1>17, <1>18, <1>19, <1>20, <1>21, <1>22, <1>23, <1>24, <1>25, <1>26, <1>27, <1>28, <1>29, <1>30, <1>31, <1>32, <1>33, <1>34, <1>35, <1>36, <1>37, <1>38, <1>39, <1>40, <1>41, <1>42, <1>43, <1>44, <1>tv36, <1>tv37, <1>g9, <1>g10, <1>g11, <1>g12 DEF IndInv, IndRest, TypeOK
====
