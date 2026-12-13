---- MODULE AppTransportProofStepCoopBeginSend ----
(***************************************************************************)
(* IndInv is kept by CoopBeginSend.                                         *)
(* Each SMT obligation is bounded by a deterministic z3 rlimit budget,     *)
(* USE SMTT("r10") below (30,000,000), never by a wall-clock timeout.      *)
(***************************************************************************)
EXTENDS AppTransportProofBase

USE SMTT("r10")

THEOREM StepCoopBeginSend == ASSUME IndInv, NEW w \in Writers, CoopBeginSend(w) PROVE IndInv'
<1> USE Assumptions DEF PartsIn, IndInv, IndRest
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
<1>t1. TV1'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV1, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t2. TV2'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV2, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t3. TV3'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV3, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t4. TV4'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV4, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t5. TV5'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV5, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t6. TV6'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV6, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t7. TV7'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV7, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t8. TV8'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV8, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t9. TV9'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV9, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t10. TV10'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV10, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t11. TV11'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV11, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t12. TV12'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV12, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t13. TV13'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV13, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t14. TV14'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV14, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t15. TV15'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV15, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t16. TV16'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV16, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t17. TV17'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV17, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t18. TV18'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV18, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t19. TV19'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV19, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t20. TV20'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV20, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t21. TV21'
  BY <1>0 DEF CoopBeginSend, TypeOK, TV19, TV20, TV21, TV22, Ticket, LinkInv, L41, Lends
<1>t22. TV22'
  BY <1>0, <1>q DEF CoopBeginSend, TypeOK, TV7, TV22, Ticket
<1>t23. TV23'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV23, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t24. TV24'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV24, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t25. TV25'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV25, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t26. TV26'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV26, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t27. TV27'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV27, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t28. TV28'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV28, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t29. TV29'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV29, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t30. TV30'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV30, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t31. TV31'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV31, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t32. TV32'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV32, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t33. TV33'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV33, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t34. TV34'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV34, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t35. TV35'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV35, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t36. TV36'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV36, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>t37. TV37'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, TV37, TypeOK, TV1, TV3, TV6, TV13, TV20, TV22, Ticket, IdleTicket, Answers, Machine, Gone, Ended, EndOf, Done
<1>g1. G1'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, G1, TypeOK, TV22, Ticket, IdleTicket, OnLink, Lends, G1, G3, G4, G5, G6, G7, G9, G10, G11, G12, LinkInv, L8, L40
<1>g2. G2'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, G2, TypeOK, TV22, Ticket, IdleTicket, OnLink, Lends, G1, G3, G4, G5, G6, G7, G9, G10, G11, G12, LinkInv, L8, L40
<1>g3. G3'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, G3, TypeOK, TV22, Ticket, IdleTicket, OnLink, Lends, G1, G3, G4, G5, G6, G7, G9, G10, G11, G12, LinkInv, L8, L40
<1>g4. G4'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, G4, TypeOK, TV22, Ticket, IdleTicket, OnLink, Lends, G1, G3, G4, G5, G6, G7, G9, G10, G11, G12, LinkInv, L8, L40
<1>g5. G5'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, G5, TypeOK, TV22, Ticket, IdleTicket, OnLink, Lends, G1, G3, G4, G5, G6, G7, G9, G10, G11, G12, LinkInv, L8, L40
<1>g6. G6'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, G6, TypeOK, TV22, Ticket, IdleTicket, OnLink, Lends, G1, G3, G4, G5, G6, G7, G9, G10, G11, G12, LinkInv, L8, L40
<1>g7. G7'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, G7, TypeOK, TV22, Ticket, IdleTicket, OnLink, Lends, G1, G3, G4, G5, G6, G7, G9, G10, G11, G12, LinkInv, L8, L40
<1>g8. G8'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, G8, TypeOK, TV22, Ticket, IdleTicket, OnLink, Lends, G1, G3, G4, G5, G6, G7, G9, G10, G11, G12, LinkInv, L8, L40
<1>g9. G9'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, G9, TypeOK, TV22, Ticket, IdleTicket, OnLink, Lends, G1, G3, G4, G5, G6, G7, G9, G10, G11, G12, LinkInv, L8, L40
<1>g10. G10'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, G10, TypeOK, TV22, Ticket, IdleTicket, OnLink, Lends, G1, G3, G4, G5, G6, G7, G9, G10, G11, G12, LinkInv, L8, L40
<1>g11. G11'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, G11, TypeOK, TV22, Ticket, IdleTicket, OnLink, Lends, G1, G3, G4, G5, G6, G7, G9, G10, G11, G12, LinkInv, L8, L40
<1>g12. G12'
  BY <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, G12, TypeOK, TV22, Ticket, IdleTicket, OnLink, Lends, G1, G3, G4, G5, G6, G7, G9, G10, G11, G12, LinkInv, L8, L40
<1>lk. ASSUME NEW j \in Links PROVE LinkInv(j)'
  <2>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
    OBVIOUS
  <2>1. L1(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L1, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>2. L2(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L2, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>3. L3(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L3, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>4. L4(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L4, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>5. L5(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L5, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>6. L6(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L6, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>7. L7(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L7, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>8. L8(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L8, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>9. L9(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L9, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>10. L10(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L10, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>11. L11(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L11, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>12. L12(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L12, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>13. L13(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L13, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>14. L14(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L14, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>15. L15(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L15, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>16. L16(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L16, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>17. L17(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L17, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>18. L18(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L18, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>19. L19(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L19, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>20. L20(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L20, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>21. L21(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L21, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>22. L22(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L22, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>23. L23(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L23, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>24. L24(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L24, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>25. L25(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L25, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>26. L26(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L26, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>27. L27(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L27, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>28. L28(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L28, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>29. L29(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L29, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>30. L30(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L30, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>31. L31(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L31, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>32. L32(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L32, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>33. L33(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L33, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>34. L34(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L34, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>35. L35(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L35, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>36. L36(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>37. L37(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L37, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>38. L38(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L38, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>39. L39(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L39, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>40. L40(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L40, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>41. L41(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L41, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>42. L42(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L42, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>43. L43(j)'
    BY <2>0, <1>0, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>x DEF CoopBeginSend, L43, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43 DEF LinkInv
<1>. QED
  BY <1>t1, <1>t2, <1>t3, <1>t4, <1>t5, <1>t6, <1>t7, <1>t8, <1>t9, <1>t10, <1>t11, <1>t12, <1>t13, <1>t14, <1>t15, <1>t16, <1>t17, <1>t18, <1>t19, <1>t20, <1>t21, <1>t22, <1>t23, <1>t24, <1>t25, <1>t26, <1>t27, <1>t28, <1>t29, <1>t30, <1>t31, <1>t32, <1>t33, <1>t34, <1>t35, <1>t36, <1>t37, <1>g1, <1>g2, <1>g3, <1>g4, <1>g5, <1>g6, <1>g7, <1>g8, <1>g9, <1>g10, <1>g11, <1>g12, <1>lk DEF IndInv, IndRest, TypeOK
====
