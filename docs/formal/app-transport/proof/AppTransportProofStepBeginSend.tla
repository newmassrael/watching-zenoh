---- MODULE AppTransportProofStepBeginSend ----
(***************************************************************************)
(* IndInv is kept by BeginSend.                                             *)
(***************************************************************************)
EXTENDS AppTransportProofBase

THEOREM StepBeginSend == ASSUME IndInv, NEW w \in Writers, NEW l \in Links, BeginSend(w, l) PROVE IndInv'
<1> USE Assumptions DEF PartsIn, IndInv, IndRest
<1>0. tk[w] = IdleTicket /\ ~sending[l]
  BY DEF BeginSend, G2
<1>p. PICK n \in 1..(wanted[l] - off[l]) :
        /\ tk' = [tk EXCEPT ![w] = [ph |-> "out", l |-> l, seen |-> writables[l], s |-> off[l], n |-> n,
                                     ans |-> "none", k |-> 0]]
        /\ offEnd' = [offEnd EXCEPT ![l] = off[l] + n]
  BY DEF BeginSend
<1>q. \A v \in Writers : tk'[v] = IF v = w THEN [ph |-> "out", l |-> l, seen |-> writables[l],
                                                  s |-> off[l], n |-> n, ans |-> "none", k |-> 0]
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
<1>1. TV1'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV1, TypeOK
<1>2. TV2'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV2, TypeOK
<1>3. TV3'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV3, TypeOK
<1>4. TV4'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV4, TypeOK
<1>5. TV5'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV5, TypeOK
<1>6. TV6'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV6, TypeOK
<1>7. TV7'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV7, TypeOK
<1>8. TV8'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV8, TypeOK
<1>9. TV9'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV9, TypeOK
<1>10. TV10'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV10, TypeOK
<1>11. TV11'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV11, TypeOK
<1>12. TV12'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV12, TypeOK
<1>13. TV13'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV13, TypeOK
<1>14. TV14'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV14, TypeOK
<1>15. TV15'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV15, TypeOK
<1>16. TV16'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV16, TypeOK
<1>17. TV17'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV17, TypeOK
<1>18. TV18'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV18, TypeOK
<1>19. TV19'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV19, TypeOK
<1>20. TV20'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV20, TypeOK
<1>21. TV21'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV21, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, Ticket, Answers, Machine, IdleTicket, OnLink, SawNewWritable, Done
<1>22. TV22'
  BY <1>p, <1>q DEF BeginSend, TypeOK, TV7, TV19, TV20, TV22, Ticket, Answers
<1>23. TV23'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV23, TypeOK
<1>24. TV24'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV24, TypeOK
<1>25. TV25'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV25, TypeOK
<1>26. TV26'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV26, TypeOK
<1>27. TV27'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV27, TypeOK
<1>28. TV28'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV28, TypeOK
<1>29. TV29'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV29, TypeOK
<1>30. TV30'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV30, TypeOK
<1>31. TV31'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV31, TypeOK
<1>32. TV32'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV32, TypeOK
<1>33. TV33'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV33, TypeOK
<1>34. TV34'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV34, TypeOK
<1>35. TV35'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, TV35, TypeOK
<1>tv36. TV36'
  BY DEF BeginSend, TV36, TypeOK
<1>tv37. TV37'
  BY DEF BeginSend, TV37, TypeOK
<1>36. G1'
  BY <1>q DEF G1, TypeOK, TV22, Ticket, IdleTicket
<1>37. G2'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, G2, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>38. G3'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, G3, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>39. G4'
  BY <1>q DEF G4, TypeOK, TV22, Ticket, IdleTicket
<1>40. G5'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, G5, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>41. G6'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF G6, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, Ticket, Answers, Machine, IdleTicket, OnLink
<1>42. G7'
  BY <1>q DEF G7, TypeOK, TV22, Ticket, IdleTicket
<1>43. G8'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>g9. G9'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, G9, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>g10. G10'
  BY <1>q, <1>v, <1>0 DEF BeginSend, G10, G9, Lends, SendHeld, OnLink, TypeOK, TV22, Ticket, IdleTicket
<1>g11. G11'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, G11, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>g12. G12'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
<1>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
  <2>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
    OBVIOUS
  <2>1. L1(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L1, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>2. L2(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L2, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>3. L3(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L3, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>4. L4(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L4, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>5. L5(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L5, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>6. L6(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>7. L7(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>8. L8(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>9. L9(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>10. L10(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>11. L11(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L11, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>12. L12(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>13. L13(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L13, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>14. L14(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L14, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>15. L15(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L15, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>16. L16(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L16, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>17. L17(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L17, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>18. L18(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L18, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>19. L19(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L19, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>20. L20(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L20, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>21. L21(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>22. L22(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>23. L23(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>24. L24(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L24, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>25. L25(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L25, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>26. L26(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L26, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>27. L27(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L27, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>28. L28(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L28, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>29. L29(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L29, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>30. L30(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L30, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>31. L31(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>32. L32(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L32, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>33. L33(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>34. L34(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>35. L35(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>36. L36(j)'
    BY <2>0 , <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v DEF BeginSend, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>37. L37(j)'
    BY <2>0 DEF BeginSend, L37, LinkInv, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>38. L38(j)'
    BY <2>0 DEF BeginSend, L38, LinkInv, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>39. L39(j)'
    BY <2>0 DEF BeginSend, L39, LinkInv, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>40. L40(j)'
    BY <2>0 DEF BeginSend, L40, LinkInv, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>41. L41(j)'
    BY <2>0 DEF BeginSend, L41, LinkInv, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>42. L42(j)'
    BY <2>0 DEF BeginSend, L42, LinkInv, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>43. L43(j)'
    BY <2>0 DEF BeginSend, L43, LinkInv, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43 DEF LinkInv
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6, <1>7, <1>8, <1>9, <1>10, <1>11, <1>12, <1>13, <1>14, <1>15, <1>16, <1>17, <1>18, <1>19, <1>20, <1>21, <1>22, <1>23, <1>24, <1>25, <1>26, <1>27, <1>28, <1>29, <1>30, <1>31, <1>32, <1>33, <1>34, <1>35, <1>36, <1>37, <1>38, <1>39, <1>40, <1>41, <1>42, <1>43, <1>44, <1>tv36, <1>tv37, <1>g9, <1>g10, <1>g11, <1>g12 DEF IndInv, IndRest, TypeOK
====
