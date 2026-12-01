---- MODULE AppTransportProof ----
(***************************************************************************)
(* TLAPS proof that IndInv of AppTransport is an inductive invariant of    *)
(* Spec, for every set of links and writers and every bound, with every    *)
(* part in and WritableMark = "flag", and that it implies the protocol's   *)
(* safety invariants.                                                      *)
(***************************************************************************)
EXTENDS AppTransport, TLAPS

PartsIn ==
    /\ SeeWritables = TRUE /\ ResumeAtOffset = TRUE /\ OneCallPerLink = TRUE
    /\ RefuseTakesNothing = TRUE /\ DrainedAtHalf = TRUE /\ NoCloseOnGone = TRUE
    /\ FreeWhenNoCallOut = TRUE /\ ReleaseOwesNoDrained = TRUE /\ WritableMark = "flag"

ASSUME Assumptions ==
    /\ Datagram \subseteq Links /\ MaxOut \in Nat /\ MaxIn \in Nat /\ Queue \in Nat \ {0}
    /\ MaxBlocks \in Nat /\ MaxSpurious \in Nat /\ WrapAt \in Nat \ {0}
    /\ NoLink \notin Links /\ PartsIn

Safety == OffsetIsTaken /\ HandedIsGiven /\ OneCall /\ BlockedOwed /\ CloseOnce /\ NothingOnFreed

THEOREM InitIndInv == Init => IndInv
<1> SUFFICES ASSUME Init PROVE IndInv
  OBVIOUS
<1> USE Assumptions DEF PartsIn
<1>1. TV1
  BY DEF Init, TV1, IdleTicket, Ticket, Machine
<1>2. TV2
  BY DEF Init, TV2, IdleTicket, Ticket, Machine
<1>3. TV3
  BY DEF Init, TV3, IdleTicket, Ticket, Machine
<1>4. TV4
  BY DEF Init, TV4, IdleTicket, Ticket, Machine
<1>5. TV5
  BY DEF Init, TV5, IdleTicket, Ticket, Machine
<1>6. TV6
  BY DEF Init, TV6, IdleTicket, Ticket, Machine
<1>7. TV7
  BY DEF Init, TV7, IdleTicket, Ticket, Machine
<1>8. TV8
  BY DEF Init, TV8, IdleTicket, Ticket, Machine
<1>9. TV9
  BY DEF Init, TV9, IdleTicket, Ticket, Machine
<1>10. TV10
  BY DEF Init, TV10, IdleTicket, Ticket, Machine
<1>11. TV11
  BY DEF Init, TV11, IdleTicket, Ticket, Machine
<1>12. TV12
  BY DEF Init, TV12, IdleTicket, Ticket, Machine
<1>13. TV13
  BY DEF Init, TV13, IdleTicket, Ticket, Machine
<1>14. TV14
  BY DEF Init, TV14, IdleTicket, Ticket, Machine
<1>15. TV15
  BY DEF Init, TV15, IdleTicket, Ticket, Machine
<1>16. TV16
  BY DEF Init, TV16, IdleTicket, Ticket, Machine
<1>17. TV17
  BY DEF Init, TV17, IdleTicket, Ticket, Machine
<1>18. TV18
  BY DEF Init, TV18, IdleTicket, Ticket, Machine
<1>19. TV19
  BY DEF Init, TV19, IdleTicket, Ticket, Machine
<1>20. TV20
  BY DEF Init, TV20, IdleTicket, Ticket, Machine
<1>21. TV21
  BY DEF Init, TV21, IdleTicket, Ticket, Machine
<1>22. TV22
  BY DEF Init, TV22, IdleTicket, Ticket, Machine
<1>23. TV23
  BY DEF Init, TV23, IdleTicket, Ticket, Machine
<1>24. TV24
  BY DEF Init, TV24, IdleTicket, Ticket, Machine
<1>25. TV25
  BY DEF Init, TV25, IdleTicket, Ticket, Machine
<1>26. TV26
  BY DEF Init, TV26, IdleTicket, Ticket, Machine
<1>27. TV27
  BY DEF Init, TV27, IdleTicket, Ticket, Machine
<1>28. TV28
  BY DEF Init, TV28, IdleTicket, Ticket, Machine
<1>29. TV29
  BY DEF Init, TV29, IdleTicket, Ticket, Machine
<1>30. TV30
  BY DEF Init, TV30, IdleTicket, Ticket, Machine
<1>31. TV31
  BY DEF Init, TV31, IdleTicket, Ticket, Machine
<1>32. TV32
  BY DEF Init, TV32, IdleTicket, Ticket, Machine
<1>33. TV33
  BY DEF Init, TV33, IdleTicket, Ticket, Machine
<1>34. TV34
  BY DEF Init, TV34, IdleTicket, Ticket, Machine
<1>35. TV35
  BY DEF Init, TV35, IdleTicket, Ticket, Machine
<1>36. G1
  BY DEF Init, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
<1>37. G2
  BY DEF Init, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
<1>38. G3
  BY DEF Init, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
<1>39. G4
  BY DEF Init, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
<1>40. G5
  BY DEF Init, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
<1>41. G6
  BY DEF Init, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
<1>42. G7
  BY DEF Init, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
<1>43. G8
  BY DEF Init, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
<1>44. ASSUME NEW j \in Links PROVE LinkInv(j)
  BY DEF Init, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6, <1>7, <1>8, <1>9, <1>10, <1>11, <1>12, <1>13, <1>14, <1>15, <1>16, <1>17, <1>18, <1>19, <1>20, <1>21, <1>22, <1>23, <1>24, <1>25, <1>26, <1>27, <1>28, <1>29, <1>30, <1>31, <1>32, <1>33, <1>34, <1>35, <1>36, <1>37, <1>38, <1>39, <1>40, <1>41, <1>42, <1>43, <1>44 DEF IndInv, IndRest, TypeOK

THEOREM StepIndInv == IndInv /\ [Next]_vars => IndInv'
<1> SUFFICES ASSUME IndInv, [Next]_vars PROVE IndInv'
  OBVIOUS
<1> USE Assumptions DEF PartsIn, IndInv, IndRest
<1>1. CASE UNCHANGED vars
  BY <1>1 DEF vars, tableV, callV, hostV, sessV, progV, ghostV, inV, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
<1>2. ASSUME NEW l \in Links, Reserve(l) PROVE IndInv'
  <2> USE <1>2
  <2>1. TV1'
    BY DEF Reserve, TV1, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. TV2'
    BY DEF Reserve, TV2, TypeOK
  <2>3. TV3'
    BY DEF Reserve, TV3, TypeOK
  <2>4. TV4'
    BY DEF Reserve, TV4, TypeOK
  <2>5. TV5'
    BY DEF Reserve, TV5, TypeOK
  <2>6. TV6'
    BY DEF Reserve, TV6, TypeOK
  <2>7. TV7'
    BY DEF Reserve, TV7, TypeOK
  <2>8. TV8'
    BY DEF Reserve, TV8, TypeOK
  <2>9. TV9'
    BY DEF Reserve, TV9, TypeOK
  <2>10. TV10'
    BY DEF Reserve, TV10, TypeOK
  <2>11. TV11'
    BY DEF Reserve, TV11, TypeOK
  <2>12. TV12'
    BY DEF Reserve, TV12, TypeOK
  <2>13. TV13'
    BY DEF Reserve, TV13, TypeOK
  <2>14. TV14'
    BY DEF Reserve, TV14, TypeOK
  <2>15. TV15'
    BY DEF Reserve, TV15, TypeOK
  <2>16. TV16'
    BY DEF Reserve, TV16, TypeOK
  <2>17. TV17'
    BY DEF Reserve, TV17, TypeOK
  <2>18. TV18'
    BY DEF Reserve, TV18, TypeOK
  <2>19. TV19'
    BY DEF Reserve, TV19, TypeOK
  <2>20. TV20'
    BY DEF Reserve, TV20, TypeOK
  <2>21. TV21'
    BY DEF Reserve, TV21, TypeOK
  <2>22. TV22'
    BY DEF Reserve, TV22, TypeOK
  <2>23. TV23'
    BY DEF Reserve, TV23, TypeOK
  <2>24. TV24'
    BY DEF Reserve, TV24, TypeOK
  <2>25. TV25'
    BY DEF Reserve, TV25, TypeOK
  <2>26. TV26'
    BY DEF Reserve, TV26, TypeOK
  <2>27. TV27'
    BY DEF Reserve, TV27, TypeOK
  <2>28. TV28'
    BY DEF Reserve, TV28, TypeOK
  <2>29. TV29'
    BY DEF Reserve, TV29, TypeOK
  <2>30. TV30'
    BY DEF Reserve, TV30, TypeOK
  <2>31. TV31'
    BY DEF Reserve, TV31, TypeOK
  <2>32. TV32'
    BY DEF Reserve, TV32, TypeOK
  <2>33. TV33'
    BY DEF Reserve, TV33, TypeOK
  <2>34. TV34'
    BY DEF Reserve, TV34, TypeOK
  <2>35. TV35'
    BY DEF Reserve, TV35, TypeOK
  <2>36. G1'
    BY DEF Reserve, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>37. G2'
    BY DEF Reserve, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY DEF Reserve, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY DEF Reserve, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>40. G5'
    BY DEF Reserve, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>41. G6'
    BY DEF Reserve, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>42. G7'
    BY DEF Reserve, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>43. G8'
    BY DEF Reserve, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 DEF Reserve, L1, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 DEF Reserve, L2, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 DEF Reserve, L3, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 DEF Reserve, L4, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 DEF Reserve, L5, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 DEF Reserve, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 DEF Reserve, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 DEF Reserve, L8, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 DEF Reserve, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 DEF Reserve, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 DEF Reserve, L11, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 DEF Reserve, L12, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 DEF Reserve, L13, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 DEF Reserve, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 DEF Reserve, L15, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 DEF Reserve, L16, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 DEF Reserve, L17, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 DEF Reserve, L18, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 DEF Reserve, L19, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 DEF Reserve, L20, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 DEF Reserve, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 DEF Reserve, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 DEF Reserve, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 DEF Reserve, L24, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 DEF Reserve, L25, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 DEF Reserve, L26, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 DEF Reserve, L27, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 DEF Reserve, L28, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 DEF Reserve, L29, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 DEF Reserve, L30, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 DEF Reserve, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 DEF Reserve, L32, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 DEF Reserve, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 DEF Reserve, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 DEF Reserve, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 DEF Reserve, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>3. ASSUME NEW l \in Links, Write(l) PROVE IndInv'
  <2> USE <1>3
  <2>1. TV1'
    BY DEF Write, TV1, TypeOK
  <2>2. TV2'
    BY DEF Write, TV2, TypeOK
  <2>3. TV3'
    BY DEF Write, TV3, TypeOK
  <2>4. TV4'
    BY DEF Write, TV4, TypeOK
  <2>5. TV5'
    BY DEF Write, TV5, TypeOK
  <2>6. TV6'
    BY DEF Write, TV6, TypeOK
  <2>7. TV7'
    BY DEF Write, TV7, TypeOK
  <2>8. TV8'
    BY DEF Write, TV8, TypeOK
  <2>9. TV9'
    BY DEF Write, TV9, TypeOK
  <2>10. TV10'
    BY DEF Write, TV10, TypeOK
  <2>11. TV11'
    BY DEF Write, TV11, TypeOK
  <2>12. TV12'
    BY DEF Write, TV12, TypeOK
  <2>13. TV13'
    BY DEF Write, TV13, TypeOK
  <2>14. TV14'
    BY DEF Write, TV14, TypeOK
  <2>15. TV15'
    BY DEF Write, TV15, TypeOK
  <2>16. TV16'
    BY DEF Write, TV16, TypeOK
  <2>17. TV17'
    BY DEF Write, TV17, TypeOK
  <2>18. TV18'
    BY DEF Write, TV18, TypeOK
  <2>19. TV19'
    BY DEF Write, TV19, TypeOK
  <2>20. TV20'
    BY DEF Write, TV20, TypeOK
  <2>21. TV21'
    BY DEF Write, TV21, TypeOK
  <2>22. TV22'
    BY DEF Write, TV22, TypeOK
  <2>23. TV23'
    BY DEF Write, TV23, TypeOK
  <2>24. TV24'
    BY DEF Write, TV24, TypeOK
  <2>25. TV25'
    BY DEF Write, TV25, TypeOK
  <2>26. TV26'
    BY DEF Write, TV26, TypeOK
  <2>27. TV27'
    BY DEF Write, TV27, TypeOK
  <2>28. TV28'
    BY DEF Write, TV28, TypeOK
  <2>29. TV29'
    BY DEF Write, TV29, TypeOK
  <2>30. TV30'
    BY DEF Write, TV30, TypeOK
  <2>31. TV31'
    BY DEF Write, TV31, TypeOK
  <2>32. TV32'
    BY DEF Write, TV32, TypeOK
  <2>33. TV33'
    BY DEF Write, TV33, TypeOK
  <2>34. TV34'
    BY DEF Write, TV34, TypeOK
  <2>35. TV35'
    BY DEF Write, TV35, TypeOK
  <2>36. G1'
    BY DEF Write, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>37. G2'
    BY DEF Write, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY DEF Write, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY DEF Write, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>40. G5'
    BY DEF Write, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>41. G6'
    BY DEF Write, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>42. G7'
    BY DEF Write, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>43. G8'
    BY DEF Write, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 DEF Write, L1, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 DEF Write, L2, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 DEF Write, L3, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 DEF Write, L4, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 DEF Write, L5, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 DEF Write, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 DEF Write, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 DEF Write, L8, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 DEF Write, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 DEF Write, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 DEF Write, L11, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 DEF Write, L12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 DEF Write, L13, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 DEF Write, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 DEF Write, L15, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 DEF Write, L16, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 DEF Write, L17, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 DEF Write, L18, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 DEF Write, L19, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 DEF Write, L20, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 DEF Write, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 DEF Write, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 DEF Write, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 DEF Write, L24, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 DEF Write, L25, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 DEF Write, L26, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 DEF Write, L27, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 DEF Write, L28, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 DEF Write, L29, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 DEF Write, L30, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 DEF Write, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 DEF Write, L32, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 DEF Write, L33, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 DEF Write, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 DEF Write, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 DEF Write, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>4. ASSUME NEW l \in Links, OpenCall(l) PROVE IndInv'
  <2> USE <1>4
  <2>1. TV1'
    BY DEF OpenCall, TV1, TypeOK
  <2>2. TV2'
    BY DEF OpenCall, TV2, TypeOK
  <2>3. TV3'
    BY DEF OpenCall, TV3, TypeOK
  <2>4. TV4'
    BY DEF OpenCall, TV4, TypeOK
  <2>5. TV5'
    BY DEF OpenCall, TV5, TypeOK
  <2>6. TV6'
    BY DEF OpenCall, TV6, TypeOK
  <2>7. TV7'
    BY DEF OpenCall, TV7, TypeOK
  <2>8. TV8'
    BY DEF OpenCall, TV8, TypeOK
  <2>9. TV9'
    BY DEF OpenCall, TV9, TypeOK
  <2>10. TV10'
    BY DEF OpenCall, TV10, TypeOK
  <2>11. TV11'
    BY DEF OpenCall, TV11, TypeOK
  <2>12. TV12'
    BY DEF OpenCall, TV12, TypeOK
  <2>13. TV13'
    BY DEF OpenCall, TV13, TypeOK
  <2>14. TV14'
    BY DEF OpenCall, TV14, TypeOK
  <2>15. TV15'
    BY DEF OpenCall, TV15, TypeOK
  <2>16. TV16'
    BY DEF OpenCall, TV16, TypeOK
  <2>17. TV17'
    BY DEF OpenCall, TV17, TypeOK
  <2>18. TV18'
    BY DEF OpenCall, TV18, TypeOK
  <2>19. TV19'
    BY DEF OpenCall, TV19, TypeOK
  <2>20. TV20'
    BY DEF OpenCall, TV20, TypeOK
  <2>21. TV21'
    BY DEF OpenCall, TV21, TypeOK
  <2>22. TV22'
    BY DEF OpenCall, TV22, TypeOK
  <2>23. TV23'
    BY DEF OpenCall, TV23, TypeOK
  <2>24. TV24'
    BY DEF OpenCall, TV24, TypeOK
  <2>25. TV25'
    BY DEF OpenCall, TV25, TypeOK
  <2>26. TV26'
    BY DEF OpenCall, TV26, TypeOK
  <2>27. TV27'
    BY DEF OpenCall, TV27, TypeOK
  <2>28. TV28'
    BY DEF OpenCall, TV28, TypeOK
  <2>29. TV29'
    BY DEF OpenCall, TV29, TypeOK
  <2>30. TV30'
    BY DEF OpenCall, TV30, TypeOK
  <2>31. TV31'
    BY DEF OpenCall, TV31, TypeOK
  <2>32. TV32'
    BY DEF OpenCall, TV32, TypeOK
  <2>33. TV33'
    BY DEF OpenCall, TV33, TypeOK
  <2>34. TV34'
    BY DEF OpenCall, TV34, TypeOK
  <2>35. TV35'
    BY DEF OpenCall, TV35, TypeOK
  <2>36. G1'
    BY DEF OpenCall, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>37. G2'
    BY DEF OpenCall, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY DEF OpenCall, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY DEF OpenCall, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>40. G5'
    BY DEF OpenCall, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>41. G6'
    BY DEF OpenCall, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>42. G7'
    BY DEF OpenCall, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>43. G8'
    BY DEF OpenCall, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 DEF OpenCall, L1, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 DEF OpenCall, L2, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 DEF OpenCall, L3, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 DEF OpenCall, L4, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 DEF OpenCall, L5, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 DEF OpenCall, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 DEF OpenCall, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 DEF OpenCall, L8, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 DEF OpenCall, L9, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 DEF OpenCall, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 DEF OpenCall, L11, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 DEF OpenCall, L12, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 DEF OpenCall, L13, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 DEF OpenCall, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 DEF OpenCall, L15, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 DEF OpenCall, L16, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 DEF OpenCall, L17, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 DEF OpenCall, L18, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 DEF OpenCall, L19, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 DEF OpenCall, L20, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 DEF OpenCall, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 DEF OpenCall, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 DEF OpenCall, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 DEF OpenCall, L24, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 DEF OpenCall, L25, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 DEF OpenCall, L26, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 DEF OpenCall, L27, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 DEF OpenCall, L28, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 DEF OpenCall, L29, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 DEF OpenCall, L30, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 DEF OpenCall, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 DEF OpenCall, L32, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 DEF OpenCall, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 DEF OpenCall, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 DEF OpenCall, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 DEF OpenCall, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>5. ASSUME NEW l \in Links, OpenHeard(l) PROVE IndInv'
  <2> USE <1>5
  <2>1. TV1'
    BY DEF OpenHeard, TV1, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. TV2'
    BY DEF OpenHeard, TV2, TypeOK
  <2>3. TV3'
    BY DEF OpenHeard, TV3, TypeOK
  <2>4. TV4'
    BY DEF OpenHeard, TV4, TypeOK
  <2>5. TV5'
    BY DEF OpenHeard, TV5, TypeOK
  <2>6. TV6'
    BY DEF OpenHeard, TV6, TypeOK
  <2>7. TV7'
    BY DEF OpenHeard, TV7, TypeOK
  <2>8. TV8'
    BY DEF OpenHeard, TV8, TypeOK
  <2>9. TV9'
    BY DEF OpenHeard, TV9, TypeOK
  <2>10. TV10'
    BY DEF OpenHeard, TV10, TypeOK
  <2>11. TV11'
    BY DEF OpenHeard, TV11, TypeOK
  <2>12. TV12'
    BY DEF OpenHeard, TV12, TypeOK
  <2>13. TV13'
    BY DEF OpenHeard, TV13, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>14. TV14'
    BY DEF OpenHeard, TV14, TypeOK
  <2>15. TV15'
    BY DEF OpenHeard, TV15, TypeOK
  <2>16. TV16'
    BY DEF OpenHeard, TV16, TypeOK
  <2>17. TV17'
    BY DEF OpenHeard, TV17, TypeOK
  <2>18. TV18'
    BY DEF OpenHeard, TV18, TypeOK
  <2>19. TV19'
    BY DEF OpenHeard, TV19, TypeOK
  <2>20. TV20'
    BY DEF OpenHeard, TV20, TypeOK
  <2>21. TV21'
    BY DEF OpenHeard, TV21, TypeOK
  <2>22. TV22'
    BY DEF OpenHeard, TV22, TypeOK
  <2>23. TV23'
    BY DEF OpenHeard, TV23, TypeOK
  <2>24. TV24'
    BY DEF OpenHeard, TV24, TypeOK
  <2>25. TV25'
    BY DEF OpenHeard, TV25, TypeOK
  <2>26. TV26'
    BY DEF OpenHeard, TV26, TypeOK
  <2>27. TV27'
    BY DEF OpenHeard, TV27, TypeOK
  <2>28. TV28'
    BY DEF OpenHeard, TV28, TypeOK
  <2>29. TV29'
    BY DEF OpenHeard, TV29, TypeOK
  <2>30. TV30'
    BY DEF OpenHeard, TV30, TypeOK
  <2>31. TV31'
    BY DEF OpenHeard, TV31, TypeOK
  <2>32. TV32'
    BY DEF OpenHeard, TV32, TypeOK
  <2>33. TV33'
    BY DEF OpenHeard, TV33, TypeOK
  <2>34. TV34'
    BY DEF OpenHeard, TV34, TypeOK
  <2>35. TV35'
    BY DEF OpenHeard, TV35, TypeOK
  <2>36. G1'
    BY DEF OpenHeard, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>37. G2'
    BY DEF OpenHeard, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY DEF OpenHeard, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY DEF OpenHeard, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>40. G5'
    BY DEF OpenHeard, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>41. G6'
    BY DEF OpenHeard, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>42. G7'
    BY DEF OpenHeard, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>43. G8'
    BY DEF OpenHeard, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 DEF OpenHeard, L1, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 DEF OpenHeard, L2, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 DEF OpenHeard, L3, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 DEF OpenHeard, L4, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 DEF OpenHeard, L5, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 DEF OpenHeard, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 DEF OpenHeard, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 DEF OpenHeard, L8, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 DEF OpenHeard, L9, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 DEF OpenHeard, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 DEF OpenHeard, L11, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 DEF OpenHeard, L12, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 DEF OpenHeard, L13, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 DEF OpenHeard, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 DEF OpenHeard, L15, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 DEF OpenHeard, L16, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 DEF OpenHeard, L17, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 DEF OpenHeard, L18, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 DEF OpenHeard, L19, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 DEF OpenHeard, L20, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 DEF OpenHeard, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 DEF OpenHeard, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 DEF OpenHeard, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 DEF OpenHeard, L24, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 DEF OpenHeard, L25, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 DEF OpenHeard, L26, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 DEF OpenHeard, L27, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 DEF OpenHeard, L28, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 DEF OpenHeard, L29, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 DEF OpenHeard, L30, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 DEF OpenHeard, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 DEF OpenHeard, L32, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 DEF OpenHeard, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 DEF OpenHeard, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 DEF OpenHeard, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 DEF OpenHeard, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>6. ASSUME NEW l \in Links, SessionRead(l) PROVE IndInv'
  <2> USE <1>6
  <2>1. TV1'
    BY DEF SessionRead, TV1, TypeOK
  <2>2. TV2'
    BY DEF SessionRead, TV2, TypeOK
  <2>3. TV3'
    BY DEF SessionRead, TV3, TypeOK
  <2>4. TV4'
    BY DEF SessionRead, TV4, TypeOK
  <2>5. TV5'
    BY DEF SessionRead, TV5, TypeOK
  <2>6. TV6'
    BY DEF SessionRead, TV6, TypeOK
  <2>7. TV7'
    BY DEF SessionRead, TV7, TypeOK
  <2>8. TV8'
    BY DEF SessionRead, TV8, TypeOK
  <2>9. TV9'
    BY DEF SessionRead, TV9, TypeOK
  <2>10. TV10'
    BY DEF SessionRead, TV10, TypeOK
  <2>11. TV11'
    BY DEF SessionRead, TV11, TypeOK
  <2>12. TV12'
    BY DEF SessionRead, TV12, TypeOK
  <2>13. TV13'
    BY DEF SessionRead, TV13, TypeOK
  <2>14. TV14'
    BY DEF SessionRead, TV14, TypeOK
  <2>15. TV15'
    BY DEF SessionRead, TV15, TypeOK
  <2>16. TV16'
    BY DEF SessionRead, TV16, TypeOK
  <2>17. TV17'
    BY DEF SessionRead, TV17, TypeOK
  <2>18. TV18'
    BY DEF SessionRead, TV18, TypeOK
  <2>19. TV19'
    BY DEF SessionRead, TV19, TypeOK
  <2>20. TV20'
    BY DEF SessionRead, TV20, TypeOK
  <2>21. TV21'
    BY DEF SessionRead, TV21, TypeOK
  <2>22. TV22'
    BY DEF SessionRead, TV22, TypeOK
  <2>23. TV23'
    BY DEF SessionRead, TV23, TypeOK
  <2>24. TV24'
    BY DEF SessionRead, TV24, TypeOK
  <2>25. TV25'
    BY DEF SessionRead, TV25, TypeOK
  <2>26. TV26'
    BY DEF SessionRead, TV26, TypeOK
  <2>27. TV27'
    BY DEF SessionRead, TV27, TypeOK
  <2>28. TV28'
    BY DEF SessionRead, TV28, TypeOK
  <2>29. TV29'
    BY DEF SessionRead, TV29, TypeOK
  <2>30. TV30'
    BY DEF SessionRead, TV30, TypeOK
  <2>31. TV31'
    BY DEF SessionRead, TV31, TypeOK
  <2>32. TV32'
    BY DEF SessionRead, TV32, TypeOK
  <2>33. TV33'
    BY DEF SessionRead, TV33, TypeOK
  <2>34. TV34'
    BY DEF SessionRead, TV34, TypeOK
  <2>35. TV35'
    BY DEF SessionRead, TV35, TypeOK
  <2>36. G1'
    BY DEF SessionRead, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>37. G2'
    BY DEF SessionRead, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY DEF SessionRead, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY DEF SessionRead, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>40. G5'
    BY DEF SessionRead, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>41. G6'
    BY DEF SessionRead, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>42. G7'
    BY DEF SessionRead, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>43. G8'
    BY DEF SessionRead, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 DEF SessionRead, L1, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 DEF SessionRead, L2, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 DEF SessionRead, L3, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 DEF SessionRead, L4, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 DEF SessionRead, L5, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 DEF SessionRead, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 DEF SessionRead, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 DEF SessionRead, L8, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 DEF SessionRead, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 DEF SessionRead, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 DEF SessionRead, L11, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 DEF SessionRead, L12, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 DEF SessionRead, L13, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 DEF SessionRead, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 DEF SessionRead, L15, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 DEF SessionRead, L16, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 DEF SessionRead, L17, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 DEF SessionRead, L18, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 DEF SessionRead, L19, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 DEF SessionRead, L20, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 DEF SessionRead, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 DEF SessionRead, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 DEF SessionRead, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 DEF SessionRead, L24, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 DEF SessionRead, L25, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 DEF SessionRead, L26, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 DEF SessionRead, L27, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 DEF SessionRead, L28, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 DEF SessionRead, L29, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 DEF SessionRead, L30, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 DEF SessionRead, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 DEF SessionRead, L32, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 DEF SessionRead, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 DEF SessionRead, L34, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 DEF SessionRead, L35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 DEF SessionRead, L36, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>7. ASSUME NEW l \in Links, Release(l) PROVE IndInv'
  <2> USE <1>7
  <2>1. TV1'
    BY DEF Release, TV1, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. TV2'
    BY DEF Release, TV2, TypeOK
  <2>3. TV3'
    BY DEF Release, TV3, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. TV4'
    BY DEF Release, TV4, TypeOK
  <2>5. TV5'
    BY DEF Release, TV5, TypeOK
  <2>6. TV6'
    BY DEF Release, TV6, TypeOK
  <2>7. TV7'
    BY DEF Release, TV7, TypeOK
  <2>8. TV8'
    BY DEF Release, TV8, TypeOK
  <2>9. TV9'
    BY DEF Release, TV9, TypeOK
  <2>10. TV10'
    BY DEF Release, TV10, TypeOK
  <2>11. TV11'
    BY DEF Release, TV11, TypeOK
  <2>12. TV12'
    BY DEF Release, TV12, TypeOK
  <2>13. TV13'
    BY DEF Release, TV13, TypeOK
  <2>14. TV14'
    BY DEF Release, TV14, TypeOK
  <2>15. TV15'
    BY DEF Release, TV15, TypeOK
  <2>16. TV16'
    BY DEF Release, TV16, TypeOK
  <2>17. TV17'
    BY DEF Release, TV17, TypeOK
  <2>18. TV18'
    BY DEF Release, TV18, TypeOK
  <2>19. TV19'
    BY DEF Release, TV19, TypeOK
  <2>20. TV20'
    BY DEF Release, TV20, TypeOK
  <2>21. TV21'
    BY DEF Release, TV21, TypeOK
  <2>22. TV22'
    BY DEF Release, TV22, TypeOK
  <2>23. TV23'
    BY DEF Release, TV23, TypeOK
  <2>24. TV24'
    BY DEF Release, TV24, TypeOK
  <2>25. TV25'
    BY DEF Release, TV25, TypeOK
  <2>26. TV26'
    BY DEF Release, TV26, TypeOK
  <2>27. TV27'
    BY DEF Release, TV27, TypeOK
  <2>28. TV28'
    BY DEF Release, TV28, TypeOK
  <2>29. TV29'
    BY DEF Release, TV29, TypeOK
  <2>30. TV30'
    BY DEF Release, TV30, TypeOK
  <2>31. TV31'
    BY DEF Release, TV31, TypeOK
  <2>32. TV32'
    BY DEF Release, TV32, TypeOK
  <2>33. TV33'
    BY DEF Release, TV33, TypeOK
  <2>34. TV34'
    BY DEF Release, TV34, TypeOK
  <2>35. TV35'
    BY DEF Release, TV35, TypeOK
  <2>36. G1'
    BY DEF Release, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>37. G2'
    BY DEF Release, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY DEF Release, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY DEF Release, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>40. G5'
    BY DEF Release, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>41. G6'
    BY DEF Release, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>42. G7'
    BY DEF Release, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>43. G8'
    BY DEF Release, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 DEF Release, L1, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 DEF Release, L2, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 DEF Release, L3, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 DEF Release, L4, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 DEF Release, L5, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 DEF Release, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 DEF Release, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 DEF Release, L8, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 DEF Release, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 DEF Release, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 DEF Release, L11, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 DEF Release, L12, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 DEF Release, L13, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 DEF Release, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 DEF Release, L15, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 DEF Release, L16, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 DEF Release, L17, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 DEF Release, L18, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 DEF Release, L19, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 DEF Release, L20, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 DEF Release, L21, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 DEF Release, L22, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 DEF Release, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 DEF Release, L24, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 DEF Release, L25, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 DEF Release, L26, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 DEF Release, L27, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 DEF Release, L28, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 DEF Release, L29, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 DEF Release, L30, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 DEF Release, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 DEF Release, L32, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 DEF Release, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 DEF Release, L34, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 DEF Release, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 DEF Release, L36, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>8. ASSUME NEW l \in Links, HostTakeClose(l) PROVE IndInv'
  <2> USE <1>8
  <2>1. TV1'
    BY DEF HostTakeClose, TV1, TypeOK
  <2>2. TV2'
    BY DEF HostTakeClose, TV2, TypeOK
  <2>3. TV3'
    BY DEF HostTakeClose, TV3, TypeOK
  <2>4. TV4'
    BY DEF HostTakeClose, TV4, TypeOK
  <2>5. TV5'
    BY DEF HostTakeClose, TV5, TypeOK
  <2>6. TV6'
    BY DEF HostTakeClose, TV6, TypeOK
  <2>7. TV7'
    BY DEF HostTakeClose, TV7, TypeOK
  <2>8. TV8'
    BY DEF HostTakeClose, TV8, TypeOK
  <2>9. TV9'
    BY DEF HostTakeClose, TV9, TypeOK
  <2>10. TV10'
    BY DEF HostTakeClose, TV10, TypeOK
  <2>11. TV11'
    BY DEF HostTakeClose, TV11, TypeOK
  <2>12. TV12'
    BY DEF HostTakeClose, TV12, TypeOK
  <2>13. TV13'
    BY DEF HostTakeClose, TV13, TypeOK
  <2>14. TV14'
    BY DEF HostTakeClose, TV14, TypeOK
  <2>15. TV15'
    BY DEF HostTakeClose, TV15, TypeOK
  <2>16. TV16'
    BY DEF HostTakeClose, TV16, TypeOK
  <2>17. TV17'
    BY DEF HostTakeClose, TV17, TypeOK
  <2>18. TV18'
    BY DEF HostTakeClose, TV18, TypeOK
  <2>19. TV19'
    BY DEF HostTakeClose, TV19, TypeOK
  <2>20. TV20'
    BY DEF HostTakeClose, TV20, TypeOK
  <2>21. TV21'
    BY DEF HostTakeClose, TV21, TypeOK
  <2>22. TV22'
    BY DEF HostTakeClose, TV22, TypeOK
  <2>23. TV23'
    BY DEF HostTakeClose, TV23, TypeOK
  <2>24. TV24'
    BY DEF HostTakeClose, TV24, TypeOK
  <2>25. TV25'
    BY DEF HostTakeClose, TV25, TypeOK
  <2>26. TV26'
    BY DEF HostTakeClose, TV26, TypeOK
  <2>27. TV27'
    BY DEF HostTakeClose, TV27, TypeOK
  <2>28. TV28'
    BY DEF HostTakeClose, TV28, TypeOK
  <2>29. TV29'
    BY DEF HostTakeClose, TV29, TypeOK
  <2>30. TV30'
    BY DEF HostTakeClose, TV30, TypeOK
  <2>31. TV31'
    BY DEF HostTakeClose, TV31, TypeOK
  <2>32. TV32'
    BY DEF HostTakeClose, TV32, TypeOK
  <2>33. TV33'
    BY DEF HostTakeClose, TV33, TypeOK
  <2>34. TV34'
    BY DEF HostTakeClose, TV34, TypeOK
  <2>35. TV35'
    BY DEF HostTakeClose, TV35, TypeOK
  <2>36. G1'
    BY DEF HostTakeClose, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>37. G2'
    BY DEF HostTakeClose, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY DEF HostTakeClose, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY DEF HostTakeClose, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>40. G5'
    BY DEF HostTakeClose, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>41. G6'
    BY DEF HostTakeClose, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>42. G7'
    BY DEF HostTakeClose, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>43. G8'
    BY DEF HostTakeClose, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 DEF HostTakeClose, L1, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 DEF HostTakeClose, L2, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 DEF HostTakeClose, L3, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 DEF HostTakeClose, L4, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 DEF HostTakeClose, L5, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 DEF HostTakeClose, L6, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 DEF HostTakeClose, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 DEF HostTakeClose, L8, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 DEF HostTakeClose, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 DEF HostTakeClose, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 DEF HostTakeClose, L11, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 DEF HostTakeClose, L12, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 DEF HostTakeClose, L13, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 DEF HostTakeClose, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 DEF HostTakeClose, L15, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 DEF HostTakeClose, L16, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 DEF HostTakeClose, L17, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 DEF HostTakeClose, L18, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 DEF HostTakeClose, L19, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 DEF HostTakeClose, L20, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 DEF HostTakeClose, L21, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 DEF HostTakeClose, L22, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 DEF HostTakeClose, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 DEF HostTakeClose, L24, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 DEF HostTakeClose, L25, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 DEF HostTakeClose, L26, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 DEF HostTakeClose, L27, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 DEF HostTakeClose, L28, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 DEF HostTakeClose, L29, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 DEF HostTakeClose, L30, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 DEF HostTakeClose, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 DEF HostTakeClose, L32, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 DEF HostTakeClose, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 DEF HostTakeClose, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 DEF HostTakeClose, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 DEF HostTakeClose, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>9. ASSUME NEW l \in Links, HostTakeDrained(l) PROVE IndInv'
  <2> USE <1>9
  <2>1. TV1'
    BY DEF HostTakeDrained, TV1, TypeOK
  <2>2. TV2'
    BY DEF HostTakeDrained, TV2, TypeOK
  <2>3. TV3'
    BY DEF HostTakeDrained, TV3, TypeOK
  <2>4. TV4'
    BY DEF HostTakeDrained, TV4, TypeOK
  <2>5. TV5'
    BY DEF HostTakeDrained, TV5, TypeOK
  <2>6. TV6'
    BY DEF HostTakeDrained, TV6, TypeOK
  <2>7. TV7'
    BY DEF HostTakeDrained, TV7, TypeOK
  <2>8. TV8'
    BY DEF HostTakeDrained, TV8, TypeOK
  <2>9. TV9'
    BY DEF HostTakeDrained, TV9, TypeOK
  <2>10. TV10'
    BY DEF HostTakeDrained, TV10, TypeOK
  <2>11. TV11'
    BY DEF HostTakeDrained, TV11, TypeOK
  <2>12. TV12'
    BY DEF HostTakeDrained, TV12, TypeOK
  <2>13. TV13'
    BY DEF HostTakeDrained, TV13, TypeOK
  <2>14. TV14'
    BY DEF HostTakeDrained, TV14, TypeOK
  <2>15. TV15'
    BY DEF HostTakeDrained, TV15, TypeOK
  <2>16. TV16'
    BY DEF HostTakeDrained, TV16, TypeOK
  <2>17. TV17'
    BY DEF HostTakeDrained, TV17, TypeOK
  <2>18. TV18'
    BY DEF HostTakeDrained, TV18, TypeOK
  <2>19. TV19'
    BY DEF HostTakeDrained, TV19, TypeOK
  <2>20. TV20'
    BY DEF HostTakeDrained, TV20, TypeOK
  <2>21. TV21'
    BY DEF HostTakeDrained, TV21, TypeOK
  <2>22. TV22'
    BY DEF HostTakeDrained, TV22, TypeOK
  <2>23. TV23'
    BY DEF HostTakeDrained, TV23, TypeOK
  <2>24. TV24'
    BY DEF HostTakeDrained, TV24, TypeOK
  <2>25. TV25'
    BY DEF HostTakeDrained, TV25, TypeOK
  <2>26. TV26'
    BY DEF HostTakeDrained, TV26, TypeOK
  <2>27. TV27'
    BY DEF HostTakeDrained, TV27, TypeOK
  <2>28. TV28'
    BY DEF HostTakeDrained, TV28, TypeOK
  <2>29. TV29'
    BY DEF HostTakeDrained, TV29, TypeOK
  <2>30. TV30'
    BY DEF HostTakeDrained, TV30, TypeOK
  <2>31. TV31'
    BY DEF HostTakeDrained, TV31, TypeOK
  <2>32. TV32'
    BY DEF HostTakeDrained, TV32, TypeOK
  <2>33. TV33'
    BY DEF HostTakeDrained, TV33, TypeOK
  <2>34. TV34'
    BY DEF HostTakeDrained, TV34, TypeOK
  <2>35. TV35'
    BY DEF HostTakeDrained, TV35, TypeOK
  <2>36. G1'
    BY DEF HostTakeDrained, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>37. G2'
    BY DEF HostTakeDrained, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY DEF HostTakeDrained, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY DEF HostTakeDrained, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>40. G5'
    BY DEF HostTakeDrained, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>41. G6'
    BY DEF HostTakeDrained, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>42. G7'
    BY DEF HostTakeDrained, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>43. G8'
    BY DEF HostTakeDrained, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 DEF HostTakeDrained, L1, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 DEF HostTakeDrained, L2, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 DEF HostTakeDrained, L3, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 DEF HostTakeDrained, L4, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 DEF HostTakeDrained, L5, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 DEF HostTakeDrained, L6, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 DEF HostTakeDrained, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 DEF HostTakeDrained, L8, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 DEF HostTakeDrained, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 DEF HostTakeDrained, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 DEF HostTakeDrained, L11, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 DEF HostTakeDrained, L12, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 DEF HostTakeDrained, L13, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 DEF HostTakeDrained, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 DEF HostTakeDrained, L15, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 DEF HostTakeDrained, L16, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 DEF HostTakeDrained, L17, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 DEF HostTakeDrained, L18, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 DEF HostTakeDrained, L19, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 DEF HostTakeDrained, L20, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 DEF HostTakeDrained, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 DEF HostTakeDrained, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 DEF HostTakeDrained, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 DEF HostTakeDrained, L24, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 DEF HostTakeDrained, L25, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 DEF HostTakeDrained, L26, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 DEF HostTakeDrained, L27, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 DEF HostTakeDrained, L28, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 DEF HostTakeDrained, L29, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 DEF HostTakeDrained, L30, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 DEF HostTakeDrained, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 DEF HostTakeDrained, L32, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 DEF HostTakeDrained, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 DEF HostTakeDrained, L34, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 DEF HostTakeDrained, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 DEF HostTakeDrained, L36, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>10. ASSUME NEW l \in Links, ProgramOpenReturns(l) PROVE IndInv'
  <2> USE <1>10
  <2>1. TV1'
    BY DEF ProgramOpenReturns, TV1, TypeOK
  <2>2. TV2'
    BY DEF ProgramOpenReturns, TV2, TypeOK
  <2>3. TV3'
    BY DEF ProgramOpenReturns, TV3, TypeOK
  <2>4. TV4'
    BY DEF ProgramOpenReturns, TV4, TypeOK
  <2>5. TV5'
    BY DEF ProgramOpenReturns, TV5, TypeOK
  <2>6. TV6'
    BY DEF ProgramOpenReturns, TV6, TypeOK
  <2>7. TV7'
    BY DEF ProgramOpenReturns, TV7, TypeOK
  <2>8. TV8'
    BY DEF ProgramOpenReturns, TV8, TypeOK
  <2>9. TV9'
    BY DEF ProgramOpenReturns, TV9, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>10. TV10'
    BY DEF ProgramOpenReturns, TV10, TypeOK
  <2>11. TV11'
    BY DEF ProgramOpenReturns, TV11, TypeOK
  <2>12. TV12'
    BY DEF ProgramOpenReturns, TV12, TypeOK
  <2>13. TV13'
    BY DEF ProgramOpenReturns, TV13, TypeOK
  <2>14. TV14'
    BY DEF ProgramOpenReturns, TV14, TypeOK
  <2>15. TV15'
    BY DEF ProgramOpenReturns, TV15, TypeOK
  <2>16. TV16'
    BY DEF ProgramOpenReturns, TV16, TypeOK
  <2>17. TV17'
    BY DEF ProgramOpenReturns, TV17, TypeOK
  <2>18. TV18'
    BY DEF ProgramOpenReturns, TV18, TypeOK
  <2>19. TV19'
    BY DEF ProgramOpenReturns, TV19, TypeOK
  <2>20. TV20'
    BY DEF ProgramOpenReturns, TV20, TypeOK
  <2>21. TV21'
    BY DEF ProgramOpenReturns, TV21, TypeOK
  <2>22. TV22'
    BY DEF ProgramOpenReturns, TV22, TypeOK
  <2>23. TV23'
    BY DEF ProgramOpenReturns, TV23, TypeOK
  <2>24. TV24'
    BY DEF ProgramOpenReturns, TV24, TypeOK
  <2>25. TV25'
    BY DEF ProgramOpenReturns, TV25, TypeOK
  <2>26. TV26'
    BY DEF ProgramOpenReturns, TV26, TypeOK
  <2>27. TV27'
    BY DEF ProgramOpenReturns, TV27, TypeOK
  <2>28. TV28'
    BY DEF ProgramOpenReturns, TV28, TypeOK
  <2>29. TV29'
    BY DEF ProgramOpenReturns, TV29, TypeOK
  <2>30. TV30'
    BY DEF ProgramOpenReturns, TV30, TypeOK
  <2>31. TV31'
    BY DEF ProgramOpenReturns, TV31, TypeOK
  <2>32. TV32'
    BY DEF ProgramOpenReturns, TV32, TypeOK
  <2>33. TV33'
    BY DEF ProgramOpenReturns, TV33, TypeOK
  <2>34. TV34'
    BY DEF ProgramOpenReturns, TV34, TypeOK
  <2>35. TV35'
    BY DEF ProgramOpenReturns, TV35, TypeOK
  <2>36. G1'
    BY DEF ProgramOpenReturns, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>37. G2'
    BY DEF ProgramOpenReturns, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY DEF ProgramOpenReturns, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY DEF ProgramOpenReturns, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>40. G5'
    BY DEF ProgramOpenReturns, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>41. G6'
    BY DEF ProgramOpenReturns, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>42. G7'
    BY DEF ProgramOpenReturns, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>43. G8'
    BY DEF ProgramOpenReturns, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 DEF ProgramOpenReturns, L1, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 DEF ProgramOpenReturns, L2, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 DEF ProgramOpenReturns, L3, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 DEF ProgramOpenReturns, L4, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 DEF ProgramOpenReturns, L5, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 DEF ProgramOpenReturns, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 DEF ProgramOpenReturns, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 DEF ProgramOpenReturns, L8, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 DEF ProgramOpenReturns, L9, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 DEF ProgramOpenReturns, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 DEF ProgramOpenReturns, L11, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 DEF ProgramOpenReturns, L12, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 DEF ProgramOpenReturns, L13, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 DEF ProgramOpenReturns, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 DEF ProgramOpenReturns, L15, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 DEF ProgramOpenReturns, L16, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 DEF ProgramOpenReturns, L17, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 DEF ProgramOpenReturns, L18, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 DEF ProgramOpenReturns, L19, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 DEF ProgramOpenReturns, L20, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 DEF ProgramOpenReturns, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 DEF ProgramOpenReturns, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 DEF ProgramOpenReturns, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 DEF ProgramOpenReturns, L24, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 DEF ProgramOpenReturns, L25, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 DEF ProgramOpenReturns, L26, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 DEF ProgramOpenReturns, L27, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 DEF ProgramOpenReturns, L28, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 DEF ProgramOpenReturns, L29, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 DEF ProgramOpenReturns, L30, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 DEF ProgramOpenReturns, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 DEF ProgramOpenReturns, L32, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 DEF ProgramOpenReturns, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 DEF ProgramOpenReturns, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 DEF ProgramOpenReturns, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 DEF ProgramOpenReturns, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>11. ASSUME NEW l \in Links, ProgramCloseReturns(l) PROVE IndInv'
  <2> USE <1>11
  <2>1. TV1'
    BY DEF ProgramCloseReturns, TV1, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. TV2'
    BY DEF ProgramCloseReturns, TV2, TypeOK
  <2>3. TV3'
    BY DEF ProgramCloseReturns, TV3, TypeOK
  <2>4. TV4'
    BY DEF ProgramCloseReturns, TV4, TypeOK
  <2>5. TV5'
    BY DEF ProgramCloseReturns, TV5, TypeOK
  <2>6. TV6'
    BY DEF ProgramCloseReturns, TV6, TypeOK
  <2>7. TV7'
    BY DEF ProgramCloseReturns, TV7, TypeOK
  <2>8. TV8'
    BY DEF ProgramCloseReturns, TV8, TypeOK
  <2>9. TV9'
    BY DEF ProgramCloseReturns, TV9, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>10. TV10'
    BY DEF ProgramCloseReturns, TV10, TypeOK
  <2>11. TV11'
    BY DEF ProgramCloseReturns, TV11, TypeOK
  <2>12. TV12'
    BY DEF ProgramCloseReturns, TV12, TypeOK
  <2>13. TV13'
    BY DEF ProgramCloseReturns, TV13, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>14. TV14'
    BY DEF ProgramCloseReturns, TV14, TypeOK
  <2>15. TV15'
    BY DEF ProgramCloseReturns, TV15, TypeOK
  <2>16. TV16'
    BY DEF ProgramCloseReturns, TV16, TypeOK
  <2>17. TV17'
    BY DEF ProgramCloseReturns, TV17, TypeOK
  <2>18. TV18'
    BY DEF ProgramCloseReturns, TV18, TypeOK
  <2>19. TV19'
    BY DEF ProgramCloseReturns, TV19, TypeOK
  <2>20. TV20'
    BY DEF ProgramCloseReturns, TV20, TypeOK
  <2>21. TV21'
    BY DEF ProgramCloseReturns, TV21, TypeOK
  <2>22. TV22'
    BY DEF ProgramCloseReturns, TV22, TypeOK
  <2>23. TV23'
    BY DEF ProgramCloseReturns, TV23, TypeOK
  <2>24. TV24'
    BY DEF ProgramCloseReturns, TV24, TypeOK
  <2>25. TV25'
    BY DEF ProgramCloseReturns, TV25, TypeOK
  <2>26. TV26'
    BY DEF ProgramCloseReturns, TV26, TypeOK
  <2>27. TV27'
    BY DEF ProgramCloseReturns, TV27, TypeOK
  <2>28. TV28'
    BY DEF ProgramCloseReturns, TV28, TypeOK
  <2>29. TV29'
    BY DEF ProgramCloseReturns, TV29, TypeOK
  <2>30. TV30'
    BY DEF ProgramCloseReturns, TV30, TypeOK
  <2>31. TV31'
    BY DEF ProgramCloseReturns, TV31, TypeOK
  <2>32. TV32'
    BY DEF ProgramCloseReturns, TV32, TypeOK
  <2>33. TV33'
    BY DEF ProgramCloseReturns, TV33, TypeOK
  <2>34. TV34'
    BY DEF ProgramCloseReturns, TV34, TypeOK
  <2>35. TV35'
    BY DEF ProgramCloseReturns, TV35, TypeOK
  <2>36. G1'
    BY DEF ProgramCloseReturns, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>37. G2'
    BY DEF ProgramCloseReturns, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY DEF ProgramCloseReturns, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY DEF ProgramCloseReturns, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>40. G5'
    BY DEF ProgramCloseReturns, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>41. G6'
    BY DEF ProgramCloseReturns, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>42. G7'
    BY DEF ProgramCloseReturns, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>43. G8'
    BY DEF ProgramCloseReturns, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 DEF ProgramCloseReturns, L1, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 DEF ProgramCloseReturns, L2, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 DEF ProgramCloseReturns, L3, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 DEF ProgramCloseReturns, L4, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 DEF ProgramCloseReturns, L5, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 DEF ProgramCloseReturns, L6, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 DEF ProgramCloseReturns, L7, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 DEF ProgramCloseReturns, L8, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 DEF ProgramCloseReturns, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 DEF ProgramCloseReturns, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 DEF ProgramCloseReturns, L11, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 DEF ProgramCloseReturns, L12, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 DEF ProgramCloseReturns, L13, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 DEF ProgramCloseReturns, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 DEF ProgramCloseReturns, L15, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 DEF ProgramCloseReturns, L16, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 DEF ProgramCloseReturns, L17, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 DEF ProgramCloseReturns, L18, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 DEF ProgramCloseReturns, L19, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 DEF ProgramCloseReturns, L20, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 DEF ProgramCloseReturns, L21, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 DEF ProgramCloseReturns, L22, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 DEF ProgramCloseReturns, L23, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 DEF ProgramCloseReturns, L24, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 DEF ProgramCloseReturns, L25, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 DEF ProgramCloseReturns, L26, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 DEF ProgramCloseReturns, L27, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 DEF ProgramCloseReturns, L28, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 DEF ProgramCloseReturns, L29, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 DEF ProgramCloseReturns, L30, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 DEF ProgramCloseReturns, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 DEF ProgramCloseReturns, L32, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 DEF ProgramCloseReturns, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 DEF ProgramCloseReturns, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 DEF ProgramCloseReturns, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 DEF ProgramCloseReturns, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>12. ASSUME NEW l \in Links, ProgramDrainedReturns(l) PROVE IndInv'
  <2> USE <1>12
  <2>1. TV1'
    BY DEF ProgramDrainedReturns, TV1, TypeOK
  <2>2. TV2'
    BY DEF ProgramDrainedReturns, TV2, TypeOK
  <2>3. TV3'
    BY DEF ProgramDrainedReturns, TV3, TypeOK
  <2>4. TV4'
    BY DEF ProgramDrainedReturns, TV4, TypeOK
  <2>5. TV5'
    BY DEF ProgramDrainedReturns, TV5, TypeOK
  <2>6. TV6'
    BY DEF ProgramDrainedReturns, TV6, TypeOK
  <2>7. TV7'
    BY DEF ProgramDrainedReturns, TV7, TypeOK
  <2>8. TV8'
    BY DEF ProgramDrainedReturns, TV8, TypeOK
  <2>9. TV9'
    BY DEF ProgramDrainedReturns, TV9, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>10. TV10'
    BY DEF ProgramDrainedReturns, TV10, TypeOK
  <2>11. TV11'
    BY DEF ProgramDrainedReturns, TV11, TypeOK
  <2>12. TV12'
    BY DEF ProgramDrainedReturns, TV12, TypeOK
  <2>13. TV13'
    BY DEF ProgramDrainedReturns, TV13, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>14. TV14'
    BY DEF ProgramDrainedReturns, TV14, TypeOK
  <2>15. TV15'
    BY DEF ProgramDrainedReturns, TV15, TypeOK
  <2>16. TV16'
    BY DEF ProgramDrainedReturns, TV16, TypeOK
  <2>17. TV17'
    BY DEF ProgramDrainedReturns, TV17, TypeOK
  <2>18. TV18'
    BY DEF ProgramDrainedReturns, TV18, TypeOK
  <2>19. TV19'
    BY DEF ProgramDrainedReturns, TV19, TypeOK
  <2>20. TV20'
    BY DEF ProgramDrainedReturns, TV20, TypeOK
  <2>21. TV21'
    BY DEF ProgramDrainedReturns, TV21, TypeOK
  <2>22. TV22'
    BY DEF ProgramDrainedReturns, TV22, TypeOK
  <2>23. TV23'
    BY DEF ProgramDrainedReturns, TV23, TypeOK
  <2>24. TV24'
    BY DEF ProgramDrainedReturns, TV24, TypeOK
  <2>25. TV25'
    BY DEF ProgramDrainedReturns, TV25, TypeOK
  <2>26. TV26'
    BY DEF ProgramDrainedReturns, TV26, TypeOK
  <2>27. TV27'
    BY DEF ProgramDrainedReturns, TV27, TypeOK
  <2>28. TV28'
    BY DEF ProgramDrainedReturns, TV28, TypeOK
  <2>29. TV29'
    BY DEF ProgramDrainedReturns, TV29, TypeOK
  <2>30. TV30'
    BY DEF ProgramDrainedReturns, TV30, TypeOK
  <2>31. TV31'
    BY DEF ProgramDrainedReturns, TV31, TypeOK
  <2>32. TV32'
    BY DEF ProgramDrainedReturns, TV32, TypeOK
  <2>33. TV33'
    BY DEF ProgramDrainedReturns, TV33, TypeOK
  <2>34. TV34'
    BY DEF ProgramDrainedReturns, TV34, TypeOK
  <2>35. TV35'
    BY DEF ProgramDrainedReturns, TV35, TypeOK
  <2>36. G1'
    BY DEF ProgramDrainedReturns, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>37. G2'
    BY DEF ProgramDrainedReturns, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY DEF ProgramDrainedReturns, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY DEF ProgramDrainedReturns, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>40. G5'
    BY DEF ProgramDrainedReturns, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>41. G6'
    BY DEF ProgramDrainedReturns, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>42. G7'
    BY DEF ProgramDrainedReturns, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>43. G8'
    BY DEF ProgramDrainedReturns, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 DEF ProgramDrainedReturns, L1, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 DEF ProgramDrainedReturns, L2, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 DEF ProgramDrainedReturns, L3, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 DEF ProgramDrainedReturns, L4, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 DEF ProgramDrainedReturns, L5, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 DEF ProgramDrainedReturns, L6, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 DEF ProgramDrainedReturns, L7, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 DEF ProgramDrainedReturns, L8, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 DEF ProgramDrainedReturns, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 DEF ProgramDrainedReturns, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 DEF ProgramDrainedReturns, L11, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 DEF ProgramDrainedReturns, L12, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 DEF ProgramDrainedReturns, L13, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 DEF ProgramDrainedReturns, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 DEF ProgramDrainedReturns, L15, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 DEF ProgramDrainedReturns, L16, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 DEF ProgramDrainedReturns, L17, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 DEF ProgramDrainedReturns, L18, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 DEF ProgramDrainedReturns, L19, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 DEF ProgramDrainedReturns, L20, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 DEF ProgramDrainedReturns, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 DEF ProgramDrainedReturns, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 DEF ProgramDrainedReturns, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 DEF ProgramDrainedReturns, L24, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 DEF ProgramDrainedReturns, L25, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 DEF ProgramDrainedReturns, L26, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 DEF ProgramDrainedReturns, L27, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 DEF ProgramDrainedReturns, L28, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 DEF ProgramDrainedReturns, L29, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 DEF ProgramDrainedReturns, L30, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 DEF ProgramDrainedReturns, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 DEF ProgramDrainedReturns, L32, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 DEF ProgramDrainedReturns, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 DEF ProgramDrainedReturns, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 DEF ProgramDrainedReturns, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 DEF ProgramDrainedReturns, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>13. ASSUME NEW l \in Links, Connected(l) PROVE IndInv'
  <2> USE <1>13
  <2>1. TV1'
    BY DEF Connected, TV1, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. TV2'
    BY DEF Connected, TV2, TypeOK
  <2>3. TV3'
    BY DEF Connected, TV3, TypeOK
  <2>4. TV4'
    BY DEF Connected, TV4, TypeOK
  <2>5. TV5'
    BY DEF Connected, TV5, TypeOK
  <2>6. TV6'
    BY DEF Connected, TV6, TypeOK
  <2>7. TV7'
    BY DEF Connected, TV7, TypeOK
  <2>8. TV8'
    BY DEF Connected, TV8, TypeOK
  <2>9. TV9'
    BY DEF Connected, TV9, TypeOK
  <2>10. TV10'
    BY DEF Connected, TV10, TypeOK
  <2>11. TV11'
    BY DEF Connected, TV11, TypeOK
  <2>12. TV12'
    BY DEF Connected, TV12, TypeOK
  <2>13. TV13'
    BY DEF Connected, TV13, TypeOK
  <2>14. TV14'
    BY DEF Connected, TV14, TypeOK
  <2>15. TV15'
    BY DEF Connected, TV15, TypeOK
  <2>16. TV16'
    BY DEF Connected, TV16, TypeOK
  <2>17. TV17'
    BY DEF Connected, TV17, TypeOK
  <2>18. TV18'
    BY DEF Connected, TV18, TypeOK
  <2>19. TV19'
    BY DEF Connected, TV19, TypeOK
  <2>20. TV20'
    BY DEF Connected, TV20, TypeOK
  <2>21. TV21'
    BY DEF Connected, TV21, TypeOK
  <2>22. TV22'
    BY DEF Connected, TV22, TypeOK
  <2>23. TV23'
    BY DEF Connected, TV23, TypeOK
  <2>24. TV24'
    BY DEF Connected, TV24, TypeOK
  <2>25. TV25'
    BY DEF Connected, TV25, TypeOK
  <2>26. TV26'
    BY DEF Connected, TV26, TypeOK
  <2>27. TV27'
    BY DEF Connected, TV27, TypeOK
  <2>28. TV28'
    BY DEF Connected, TV28, TypeOK
  <2>29. TV29'
    BY DEF Connected, TV29, TypeOK
  <2>30. TV30'
    BY DEF Connected, TV30, TypeOK
  <2>31. TV31'
    BY DEF Connected, TV31, TypeOK
  <2>32. TV32'
    BY DEF Connected, TV32, TypeOK
  <2>33. TV33'
    BY DEF Connected, TV33, TypeOK
  <2>34. TV34'
    BY DEF Connected, TV34, TypeOK
  <2>35. TV35'
    BY DEF Connected, TV35, TypeOK
  <2>36. G1'
    BY DEF Connected, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>37. G2'
    BY DEF Connected, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY DEF Connected, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY DEF Connected, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>40. G5'
    BY DEF Connected, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>41. G6'
    BY DEF Connected, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>42. G7'
    BY DEF Connected, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>43. G8'
    BY DEF Connected, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 DEF Connected, L1, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 DEF Connected, L2, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 DEF Connected, L3, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 DEF Connected, L4, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 DEF Connected, L5, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 DEF Connected, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 DEF Connected, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 DEF Connected, L8, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 DEF Connected, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 DEF Connected, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 DEF Connected, L11, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 DEF Connected, L12, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 DEF Connected, L13, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 DEF Connected, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 DEF Connected, L15, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 DEF Connected, L16, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 DEF Connected, L17, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 DEF Connected, L18, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 DEF Connected, L19, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 DEF Connected, L20, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 DEF Connected, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 DEF Connected, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 DEF Connected, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 DEF Connected, L24, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 DEF Connected, L25, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 DEF Connected, L26, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 DEF Connected, L27, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 DEF Connected, L28, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 DEF Connected, L29, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 DEF Connected, L30, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 DEF Connected, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 DEF Connected, L32, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 DEF Connected, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 DEF Connected, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 DEF Connected, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 DEF Connected, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>14. ASSUME NEW l \in Links, ProgramClosed(l) PROVE IndInv'
  <2> USE <1>14
  <2>1. TV1'
    BY DEF ProgramClosed, TV1, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>2. TV2'
    BY DEF ProgramClosed, TV2, TypeOK
  <2>3. TV3'
    BY DEF ProgramClosed, TV3, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>4. TV4'
    BY DEF ProgramClosed, TV4, TypeOK
  <2>5. TV5'
    BY DEF ProgramClosed, TV5, TypeOK
  <2>6. TV6'
    BY DEF ProgramClosed, TV6, TypeOK
  <2>7. TV7'
    BY DEF ProgramClosed, TV7, TypeOK
  <2>8. TV8'
    BY DEF ProgramClosed, TV8, TypeOK
  <2>9. TV9'
    BY DEF ProgramClosed, TV9, TypeOK
  <2>10. TV10'
    BY DEF ProgramClosed, TV10, TypeOK
  <2>11. TV11'
    BY DEF ProgramClosed, TV11, TypeOK
  <2>12. TV12'
    BY DEF ProgramClosed, TV12, TypeOK
  <2>13. TV13'
    BY DEF ProgramClosed, TV13, TypeOK
  <2>14. TV14'
    BY DEF ProgramClosed, TV14, TypeOK
  <2>15. TV15'
    BY DEF ProgramClosed, TV15, TypeOK
  <2>16. TV16'
    BY DEF ProgramClosed, TV16, TypeOK
  <2>17. TV17'
    BY DEF ProgramClosed, TV17, TypeOK
  <2>18. TV18'
    BY DEF ProgramClosed, TV18, TypeOK
  <2>19. TV19'
    BY DEF ProgramClosed, TV19, TypeOK
  <2>20. TV20'
    BY DEF ProgramClosed, TV20, TypeOK
  <2>21. TV21'
    BY DEF ProgramClosed, TV21, TypeOK
  <2>22. TV22'
    BY DEF ProgramClosed, TV22, TypeOK
  <2>23. TV23'
    BY DEF ProgramClosed, TV23, TypeOK
  <2>24. TV24'
    BY DEF ProgramClosed, TV24, TypeOK
  <2>25. TV25'
    BY DEF ProgramClosed, TV25, TypeOK
  <2>26. TV26'
    BY DEF ProgramClosed, TV26, TypeOK
  <2>27. TV27'
    BY DEF ProgramClosed, TV27, TypeOK
  <2>28. TV28'
    BY DEF ProgramClosed, TV28, TypeOK
  <2>29. TV29'
    BY DEF ProgramClosed, TV29, TypeOK
  <2>30. TV30'
    BY DEF ProgramClosed, TV30, TypeOK
  <2>31. TV31'
    BY DEF ProgramClosed, TV31, TypeOK
  <2>32. TV32'
    BY DEF ProgramClosed, TV32, TypeOK
  <2>33. TV33'
    BY DEF ProgramClosed, TV33, TypeOK
  <2>34. TV34'
    BY DEF ProgramClosed, TV34, TypeOK
  <2>35. TV35'
    BY DEF ProgramClosed, TV35, TypeOK
  <2>36. G1'
    BY DEF ProgramClosed, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>37. G2'
    BY DEF ProgramClosed, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY DEF ProgramClosed, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY DEF ProgramClosed, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>40. G5'
    BY DEF ProgramClosed, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>41. G6'
    BY DEF ProgramClosed, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>42. G7'
    BY DEF ProgramClosed, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>43. G8'
    BY DEF ProgramClosed, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 DEF ProgramClosed, L1, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 DEF ProgramClosed, L2, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 DEF ProgramClosed, L3, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 DEF ProgramClosed, L4, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 DEF ProgramClosed, L5, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 DEF ProgramClosed, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 DEF ProgramClosed, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 DEF ProgramClosed, L8, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 DEF ProgramClosed, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 DEF ProgramClosed, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 DEF ProgramClosed, L11, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 DEF ProgramClosed, L12, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 DEF ProgramClosed, L13, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 DEF ProgramClosed, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 DEF ProgramClosed, L15, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 DEF ProgramClosed, L16, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 DEF ProgramClosed, L17, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 DEF ProgramClosed, L18, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 DEF ProgramClosed, L19, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 DEF ProgramClosed, L20, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 DEF ProgramClosed, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 DEF ProgramClosed, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 DEF ProgramClosed, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 DEF ProgramClosed, L24, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 DEF ProgramClosed, L25, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 DEF ProgramClosed, L26, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 DEF ProgramClosed, L27, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 DEF ProgramClosed, L28, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 DEF ProgramClosed, L29, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 DEF ProgramClosed, L30, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 DEF ProgramClosed, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 DEF ProgramClosed, L32, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 DEF ProgramClosed, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 DEF ProgramClosed, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 DEF ProgramClosed, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 DEF ProgramClosed, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>15. ASSUME NEW l \in Links, Writable(l) PROVE IndInv'
  <2> USE <1>15
  <2>1. TV1'
    <3>1. m \in [Links -> Machine]
      BY DEF TypeOK, TV1
    <3>2. m' = IF m[l] = "Blocked" THEN [m EXCEPT ![l] = "Open"] ELSE m
      BY DEF Writable
    <3>. QED
      BY <3>1, <3>2 DEF TV1, Machine
  <2>2. TV2'
    BY DEF Writable, TV2, TypeOK
  <2>3. TV3'
    BY DEF Writable, TV3, TypeOK
  <2>4. TV4'
    BY DEF Writable, TV4, TypeOK
  <2>5. TV5'
    BY DEF Writable, TV5, TypeOK
  <2>6. TV6'
    BY DEF Writable, TV6, TypeOK
  <2>7. TV7'
    BY DEF Writable, TV7, TypeOK
  <2>8. TV8'
    BY DEF Writable, TV8, TypeOK
  <2>9. TV9'
    BY DEF Writable, TV9, TypeOK
  <2>10. TV10'
    BY DEF Writable, TV10, TypeOK
  <2>11. TV11'
    BY DEF Writable, TV11, TypeOK
  <2>12. TV12'
    BY DEF Writable, TV12, TypeOK
  <2>13. TV13'
    BY DEF Writable, TV13, TypeOK
  <2>14. TV14'
    BY DEF Writable, TV14, TypeOK
  <2>15. TV15'
    BY DEF Writable, TV15, TypeOK
  <2>16. TV16'
    BY DEF Writable, TV16, TypeOK
  <2>17. TV17'
    BY DEF Writable, TV17, TypeOK
  <2>18. TV18'
    BY DEF Writable, TV18, TypeOK
  <2>19. TV19'
    BY DEF Writable, TV19, TypeOK
  <2>20. TV20'
    BY DEF Writable, TV20, TypeOK
  <2>21. TV21'
    BY DEF Writable, TV21, TypeOK
  <2>22. TV22'
    BY DEF Writable, TV22, TypeOK
  <2>23. TV23'
    BY DEF Writable, TV23, TypeOK
  <2>24. TV24'
    BY DEF Writable, TV24, TypeOK
  <2>25. TV25'
    BY DEF Writable, TV25, TypeOK
  <2>26. TV26'
    BY DEF Writable, TV26, TypeOK
  <2>27. TV27'
    BY DEF Writable, TV27, TypeOK
  <2>28. TV28'
    BY DEF Writable, TV28, TypeOK
  <2>29. TV29'
    BY DEF Writable, TV29, TypeOK
  <2>30. TV30'
    BY DEF Writable, TV30, TypeOK
  <2>31. TV31'
    BY DEF Writable, TV31, TypeOK
  <2>32. TV32'
    BY DEF Writable, TV32, TypeOK
  <2>33. TV33'
    BY DEF Writable, TV33, TypeOK
  <2>34. TV34'
    BY DEF Writable, TV34, TypeOK
  <2>35. TV35'
    BY DEF Writable, TV35, TypeOK
  <2>36. G1'
    BY DEF Writable, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>37. G2'
    BY DEF Writable, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY DEF Writable, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY DEF Writable, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>40. G5'
    BY DEF Writable, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>41. G6'
    BY DEF Writable, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>42. G7'
    BY DEF Writable, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>43. G8'
    BY DEF Writable, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 DEF Writable, L1, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 DEF Writable, L2, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 DEF Writable, L3, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 DEF Writable, L4, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 DEF Writable, L5, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 DEF Writable, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 DEF Writable, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 DEF Writable, L8, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 DEF Writable, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 DEF Writable, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 DEF Writable, L11, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 DEF Writable, L12, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 DEF Writable, L13, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 DEF Writable, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 DEF Writable, L15, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 DEF Writable, L16, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 DEF Writable, L17, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 DEF Writable, L18, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 DEF Writable, L19, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 DEF Writable, L20, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 DEF Writable, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 DEF Writable, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 DEF Writable, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 DEF Writable, L24, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 DEF Writable, L25, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 DEF Writable, L26, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 DEF Writable, L27, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 DEF Writable, L28, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 DEF Writable, L29, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 DEF Writable, L30, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 DEF Writable, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 DEF Writable, L32, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 DEF Writable, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 DEF Writable, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 DEF Writable, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 DEF Writable, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>16. ASSUME NEW l \in Links, Hand(l) PROVE IndInv'
  <2> USE <1>16
  <2>1. TV1'
    BY DEF Hand, TV1, TypeOK
  <2>2. TV2'
    BY DEF Hand, TV2, TypeOK
  <2>3. TV3'
    BY DEF Hand, TV3, TypeOK
  <2>4. TV4'
    BY DEF Hand, TV4, TypeOK
  <2>5. TV5'
    BY DEF Hand, TV5, TypeOK
  <2>6. TV6'
    BY DEF Hand, TV6, TypeOK
  <2>7. TV7'
    BY DEF Hand, TV7, TypeOK
  <2>8. TV8'
    BY DEF Hand, TV8, TypeOK
  <2>9. TV9'
    BY DEF Hand, TV9, TypeOK
  <2>10. TV10'
    BY DEF Hand, TV10, TypeOK
  <2>11. TV11'
    BY DEF Hand, TV11, TypeOK
  <2>12. TV12'
    BY DEF Hand, TV12, TypeOK
  <2>13. TV13'
    BY DEF Hand, TV13, TypeOK
  <2>14. TV14'
    BY DEF Hand, TV14, TypeOK
  <2>15. TV15'
    BY DEF Hand, TV15, TypeOK
  <2>16. TV16'
    BY DEF Hand, TV16, TypeOK
  <2>17. TV17'
    BY DEF Hand, TV17, TypeOK
  <2>18. TV18'
    BY DEF Hand, TV18, TypeOK
  <2>19. TV19'
    BY DEF Hand, TV19, TypeOK
  <2>20. TV20'
    BY DEF Hand, TV20, TypeOK
  <2>21. TV21'
    BY DEF Hand, TV21, TypeOK
  <2>22. TV22'
    BY DEF Hand, TV22, TypeOK
  <2>23. TV23'
    BY DEF Hand, TV23, TypeOK
  <2>24. TV24'
    BY DEF Hand, TV24, TypeOK
  <2>25. TV25'
    BY DEF Hand, TV25, TypeOK
  <2>26. TV26'
    BY DEF Hand, TV26, TypeOK
  <2>27. TV27'
    BY DEF Hand, TV27, TypeOK
  <2>28. TV28'
    BY DEF Hand, TV28, TypeOK
  <2>29. TV29'
    BY DEF Hand, TV29, TypeOK
  <2>30. TV30'
    BY DEF Hand, TV30, TypeOK
  <2>31. TV31'
    BY DEF Hand, TV31, TypeOK
  <2>32. TV32'
    BY DEF Hand, TV32, TypeOK
  <2>33. TV33'
    BY DEF Hand, TV33, TypeOK
  <2>34. TV34'
    BY DEF Hand, TV34, TypeOK
  <2>35. TV35'
    BY DEF Hand, TV35, TypeOK
  <2>36. G1'
    BY DEF Hand, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>37. G2'
    BY DEF Hand, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY DEF Hand, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY DEF Hand, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>40. G5'
    BY DEF Hand, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>41. G6'
    BY DEF Hand, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>42. G7'
    BY DEF Hand, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>43. G8'
    BY DEF Hand, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 DEF Hand, L1, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 DEF Hand, L2, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 DEF Hand, L3, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 DEF Hand, L4, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 DEF Hand, L5, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 DEF Hand, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 DEF Hand, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 DEF Hand, L8, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 DEF Hand, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 DEF Hand, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 DEF Hand, L11, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 DEF Hand, L12, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 DEF Hand, L13, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 DEF Hand, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 DEF Hand, L15, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 DEF Hand, L16, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 DEF Hand, L17, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 DEF Hand, L18, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 DEF Hand, L19, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 DEF Hand, L20, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 DEF Hand, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 DEF Hand, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 DEF Hand, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 DEF Hand, L24, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 DEF Hand, L25, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 DEF Hand, L26, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 DEF Hand, L27, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 DEF Hand, L28, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 DEF Hand, L29, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 DEF Hand, L30, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 DEF Hand, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 DEF Hand, L32, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 DEF Hand, L33, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 DEF Hand, L34, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 DEF Hand, L35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 DEF Hand, L36, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>17. ASSUME NEW w \in Writers, NEW l \in Links, BeginSend(w, l) PROVE IndInv'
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
  <2>1. TV1'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV1, TypeOK
  <2>2. TV2'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV2, TypeOK
  <2>3. TV3'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV3, TypeOK
  <2>4. TV4'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV4, TypeOK
  <2>5. TV5'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV5, TypeOK
  <2>6. TV6'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV6, TypeOK
  <2>7. TV7'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV7, TypeOK
  <2>8. TV8'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV8, TypeOK
  <2>9. TV9'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV9, TypeOK
  <2>10. TV10'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV10, TypeOK
  <2>11. TV11'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV11, TypeOK
  <2>12. TV12'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV12, TypeOK
  <2>13. TV13'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV13, TypeOK
  <2>14. TV14'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV14, TypeOK
  <2>15. TV15'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV15, TypeOK
  <2>16. TV16'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV16, TypeOK
  <2>17. TV17'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV17, TypeOK
  <2>18. TV18'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV18, TypeOK
  <2>19. TV19'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV19, TypeOK
  <2>20. TV20'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV20, TypeOK
  <2>21. TV21'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV21, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, Ticket, Answers, Machine, IdleTicket, OnLink, SawNewWritable, Done
  <2>22. TV22'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV22, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, Ticket, Answers, Machine, IdleTicket, OnLink, SawNewWritable, Done
  <2>23. TV23'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV23, TypeOK
  <2>24. TV24'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV24, TypeOK
  <2>25. TV25'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV25, TypeOK
  <2>26. TV26'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV26, TypeOK
  <2>27. TV27'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV27, TypeOK
  <2>28. TV28'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV28, TypeOK
  <2>29. TV29'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV29, TypeOK
  <2>30. TV30'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV30, TypeOK
  <2>31. TV31'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV31, TypeOK
  <2>32. TV32'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV32, TypeOK
  <2>33. TV33'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV33, TypeOK
  <2>34. TV34'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV34, TypeOK
  <2>35. TV35'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, TV35, TypeOK
  <2>36. G1'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, G1, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>37. G2'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, G2, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, G3, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, G4, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>40. G5'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, G5, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>41. G6'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF G6, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, Ticket, Answers, Machine, IdleTicket, OnLink
  <2>42. G7'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, G7, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>43. G8'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L1, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L2, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L3, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L4, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L5, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L11, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L13, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L14, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L15, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L16, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L17, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L18, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L19, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L20, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L24, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L25, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L26, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L27, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L28, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L29, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L30, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L32, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF BeginSend, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>18. ASSUME NEW w \in Writers, SendAnswered(w) PROVE IndInv'
  <2> USE <1>18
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
  <2>1. TV1'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV1, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, Ticket, Answers, Machine, IdleTicket, OnLink, SawNewWritable, Done
  <2>2. TV2'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV2, TypeOK
  <2>3. TV3'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV3, TypeOK
  <2>4. TV4'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV4, TypeOK
  <2>5. TV5'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV5, TypeOK
  <2>6. TV6'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV6, TypeOK
  <2>7. TV7'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV7, TypeOK
  <2>8. TV8'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV8, TypeOK
  <2>9. TV9'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV9, TypeOK
  <2>10. TV10'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV10, TypeOK
  <2>11. TV11'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV11, TypeOK
  <2>12. TV12'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV12, TypeOK
  <2>13. TV13'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV13, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>14. TV14'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV14, TypeOK
  <2>15. TV15'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV15, TypeOK
  <2>16. TV16'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV16, TypeOK
  <2>17. TV17'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV17, TypeOK
  <2>18. TV18'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV18, TypeOK
  <2>19. TV19'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV19, TypeOK
  <2>20. TV20'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV20, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>21. TV21'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV21, TypeOK
  <2>22. TV22'
    <3>1. IdleTicket \in Ticket
      BY Assumptions DEF IdleTicket, Ticket, Answers
    <3>. QED
      BY <2>p, <3>1 DEF TypeOK, TV22
  <2>23. TV23'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV23, TypeOK
  <2>24. TV24'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV24, TypeOK
  <2>25. TV25'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV25, TypeOK
  <2>26. TV26'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV26, TypeOK
  <2>27. TV27'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV27, TypeOK
  <2>28. TV28'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV28, TypeOK
  <2>29. TV29'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV29, TypeOK
  <2>30. TV30'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV30, TypeOK
  <2>31. TV31'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV31, TypeOK
  <2>32. TV32'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV32, TypeOK
  <2>33. TV33'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV33, TypeOK
  <2>34. TV34'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV34, TypeOK
  <2>35. TV35'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, TV35, TypeOK
  <2>36. G1'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF G1, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, Ticket, Answers, Machine, IdleTicket, OnLink
  <2>37. G2'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, G2, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, G3, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF G4, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, Ticket, Answers, Machine, IdleTicket, OnLink
  <2>40. G5'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF G5, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, Ticket, Answers, Machine, IdleTicket, OnLink
  <2>41. G6'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF G6, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, Ticket, Answers, Machine, IdleTicket, OnLink
  <2>42. G7'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF G7, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, Ticket, Answers, Machine, IdleTicket, OnLink
  <2>43. G8'
    BY <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L1, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L2, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L3, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L4, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L5, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L11, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L13, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L14, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L15, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L16, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L17, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L18, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L19, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L20, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L24, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L25, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L26, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L27, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L28, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L29, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L30, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L32, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 , <2>0, <2>p, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v DEF SendAnswered, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>19. ASSUME NEW w \in Writers, ProgramSendReturns(w) PROVE IndInv'
  <2> USE <1>19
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
  <2>1. TV1'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV1, TypeOK
  <2>2. TV2'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV2, TypeOK
  <2>3. TV3'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV3, TypeOK
  <2>4. TV4'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV4, TypeOK
  <2>5. TV5'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV5, TypeOK
  <2>6. TV6'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV6, TypeOK
  <2>7. TV7'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV7, TypeOK
  <2>8. TV8'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV8, TypeOK
  <2>9. TV9'
    <3>1. calls \in [Links -> Nat] /\ calls[ll] = 1
      BY <2>v DEF TypeOK, TV9
    <3>2. calls' = [calls EXCEPT ![ll] = @ - 1]
      BY DEF ProgramSendReturns
    <3>. QED
      BY <3>1, <3>2, <2>0 DEF TV9
  <2>10. TV10'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV10, TypeOK
  <2>11. TV11'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV11, TypeOK
  <2>12. TV12'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV12, TypeOK
  <2>13. TV13'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV13, TypeOK
  <2>14. TV14'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV14, TypeOK
  <2>15. TV15'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV15, TypeOK
  <2>16. TV16'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV16, TypeOK
  <2>17. TV17'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV17, TypeOK
  <2>18. TV18'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV18, TypeOK
  <2>19. TV19'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV19, TypeOK
  <2>20. TV20'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV20, TypeOK
  <2>21. TV21'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV21, TypeOK
  <2>22. TV22'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV22, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>23. TV23'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV23, TypeOK
  <2>24. TV24'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV24, TypeOK
  <2>25. TV25'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV25, TypeOK
  <2>26. TV26'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV26, TypeOK
  <2>27. TV27'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV27, TypeOK
  <2>28. TV28'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV28, TypeOK
  <2>29. TV29'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV29, TypeOK
  <2>30. TV30'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV30, TypeOK
  <2>31. TV31'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV31, TypeOK
  <2>32. TV32'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV32, TypeOK
  <2>33. TV33'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV33, TypeOK
  <2>34. TV34'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV34, TypeOK
  <2>35. TV35'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, TV35, TypeOK
  <2>36. G1'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF G1, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, Ticket, Answers, Machine, IdleTicket, OnLink
  <2>37. G2'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF G2, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, Ticket, Answers, Machine, IdleTicket, OnLink
  <2>38. G3'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, G3, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF G4, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, Ticket, Answers, Machine, IdleTicket, OnLink
  <2>40. G5'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF G5, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, Ticket, Answers, Machine, IdleTicket, OnLink
  <2>41. G6'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF G6, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, Ticket, Answers, Machine, IdleTicket, OnLink
  <2>42. G7'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF G7, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, Ticket, Answers, Machine, IdleTicket, OnLink
  <2>43. G8'
    BY <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L1, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      <4>1. calls \in [Links -> Nat] /\ calls[ll] = 1 /\ calls' = [calls EXCEPT ![ll] = @ - 1]
        BY <2>v DEF TypeOK, TV9, ProgramSendReturns
      <4>2. CASE j = ll
        BY <4>1, <4>2, <2>u, <2>0 DEF L2
      <4>3. CASE j # ll
        BY <4>1, <4>3, <2>u, <3>0 DEF L2, LinkInv
      <4>. QED
        BY <4>2, <4>3
    <3>3. L3(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L3, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L4, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L5, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L7, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      <4>1. UNCHANGED <<offEnd, off, wanted>>
        BY DEF ProgramSendReturns
      <4>2. \A v \in Writers : OnLink(v, j) /\ v # w => j # ll /\ tk'[v] = tk[v]
        BY <2>q, <2>0 DEF G3
      <4>3. OnLink(w, j) => j = ll
        BY <2>0 DEF OnLink
      <4>4. taken[ll] = off[ll] + t.k /\ t.k = 0 /\ offEnd[ll] = off[ll] + t.n
            /\ off[ll] + t.n <= wanted[ll]
        BY <2>0, <3>0 DEF LinkInv, L11
      <4>5. taken'[ll] = taken[ll] + tk'[w].k /\ \A i \in Links \ {ll} : taken'[i] = taken[i]
        BY <2>w, <2>0, <2>q DEF TypeOK, TV23
      <4>6. ASSUME NEW v \in Writers, OnLink(v, j)'
            PROVE /\ offEnd'[j] = off'[j] + tk'[v].n
                  /\ off'[j] + tk'[v].n <= wanted'[j]
                  /\ taken'[j] = off'[j] + tk'[v].k
        <5>1. OnLink(v, j)
          BY <4>6, <2>r
        <5>2. CASE v = w
          <6>1. j = ll
            BY <5>1, <5>2, <4>3
          <6>2. offEnd'[j] = offEnd[ll] /\ off'[j] = off[ll] /\ wanted'[j] = wanted[ll]
            BY <6>1, <4>1
          <6>3. tk'[v].n = t.n
            BY <5>2, <2>q
          <6>4. taken'[j] = off[ll] + tk'[v].k
            <7>1. off[ll] \in Nat /\ tk'[w].k \in Nat /\ t.k \in Nat
              BY <2>q, <2>0, Assumptions DEF TypeOK, TV20, TV22, Ticket
            <7>. QED
              BY <7>1, <6>1, <5>2, <4>4, <4>5
          <6>. QED
            BY <6>2, <6>3, <6>4, <4>4
        <5>3. CASE v # w
          <6>1. j # ll /\ tk'[v] = tk[v]
            BY <5>1, <5>3, <4>2
          <6>2. taken'[j] = taken[j]
            BY <6>1, <4>5
          <6>3. offEnd[j] = off[j] + tk[v].n /\ off[j] + tk[v].n <= wanted[j] /\ taken[j] = off[j] + tk[v].k
            BY <5>1, <3>0 DEF LinkInv, L11
          <6>. QED
            BY <6>1, <6>2, <6>3, <4>1
        <5>. QED
          BY <5>2, <5>3
      <4>. QED
        BY <4>6 DEF L11
    <3>12. L12(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L13, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      <4>1. /\ m' = m /\ UNCHANGED <<off, offEnd, handed, given, read, refusedFull, waitsDrained, drainDue>>
        BY DEF ProgramSendReturns
      <4>2. CASE j = ll
        <5>1. m[ll] \notin {"None", "Opening"}
          BY <2>v, <2>0, <3>0 DEF LinkInv, L15
        <5>. QED
          BY <5>1, <4>1, <4>2 DEF L15
      <4>3. CASE j # ll
        <5>1. /\ taken'[j] = taken[j] /\ fatal'[j] = fatal[j] /\ blocks'[j] = blocks[j]
              /\ owesWritable'[j] = owesWritable[j] /\ blockedAns'[j] = blockedAns[j]
          BY <4>3, <2>0 DEF ProgramSendReturns, TypeOK, TV23, TV30, TV24, TV25, TV28
        <5>. QED
          BY <5>1, <4>1, <2>s, <3>0 DEF L15, LinkInv
      <4>. QED
        BY <4>2, <4>3
    <3>16. L16(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L16, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      <4>1. UNCHANGED sinceBegin
        BY DEF ProgramSendReturns
      <4>2. \A v \in Writers : OnLink(v, j) /\ v # w => tk'[v] = tk[v]
        BY <2>q
      <4>3. \A i \in Links : owesWritable[i] => owesWritable'[i]
        BY <2>w, <2>0 DEF TypeOK, TV25
      <4>4. tk'[w].ans = "block" => owesWritable'[ll]
        BY <2>w, <2>0 DEF TypeOK, TV25
      <4>. QED
        BY <4>1, <4>2, <4>3, <4>4, <2>r, <2>0, <3>0 DEF L17, LinkInv, OnLink
    <3>18. L18(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L18, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L19, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L20, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L21, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L23, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L24, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L25, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L26, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L27, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L28, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L29, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L30, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L31, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L32, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 , <2>0, <2>q, <2>r, <2>s, <2>t, <2>u, <2>v, <2>w DEF ProgramSendReturns, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>20. ASSUME HostCall PROVE IndInv'
  <2> USE <1>20
  <2>1. TV1'
    BY DEF HostCall, TV1, TypeOK
  <2>2. TV2'
    BY DEF HostCall, TV2, TypeOK
  <2>3. TV3'
    BY DEF HostCall, TV3, TypeOK
  <2>4. TV4'
    BY DEF HostCall, TV4, TypeOK
  <2>5. TV5'
    BY DEF HostCall, TV5, TypeOK
  <2>6. TV6'
    BY DEF HostCall, TV6, TypeOK
  <2>7. TV7'
    BY DEF HostCall, TV7, TypeOK
  <2>8. TV8'
    BY DEF HostCall, TV8, TypeOK
  <2>9. TV9'
    BY DEF HostCall, TV9, TypeOK
  <2>10. TV10'
    BY DEF HostCall, TV10, TypeOK
  <2>11. TV11'
    BY DEF HostCall, TV11, TypeOK
  <2>12. TV12'
    BY DEF HostCall, TV12, TypeOK
  <2>13. TV13'
    BY DEF HostCall, TV13, TypeOK
  <2>14. TV14'
    BY DEF HostCall, TV14, TypeOK
  <2>15. TV15'
    BY DEF HostCall, TV15, TypeOK
  <2>16. TV16'
    BY DEF HostCall, TV16, TypeOK
  <2>17. TV17'
    BY DEF HostCall, TV17, TypeOK
  <2>18. TV18'
    BY DEF HostCall, TV18, TypeOK
  <2>19. TV19'
    BY DEF HostCall, TV19, TypeOK
  <2>20. TV20'
    BY DEF HostCall, TV20, TypeOK
  <2>21. TV21'
    BY DEF HostCall, TV21, TypeOK
  <2>22. TV22'
    BY DEF HostCall, TV22, TypeOK
  <2>23. TV23'
    BY DEF HostCall, TV23, TypeOK
  <2>24. TV24'
    BY DEF HostCall, TV24, TypeOK
  <2>25. TV25'
    BY DEF HostCall, TV25, TypeOK
  <2>26. TV26'
    BY DEF HostCall, TV26, TypeOK
  <2>27. TV27'
    BY DEF HostCall, TV27, TypeOK
  <2>28. TV28'
    BY DEF HostCall, TV28, TypeOK
  <2>29. TV29'
    BY DEF HostCall, TV29, TypeOK
  <2>30. TV30'
    BY DEF HostCall, TV30, TypeOK
  <2>31. TV31'
    BY DEF HostCall, TV31, TypeOK
  <2>32. TV32'
    BY DEF HostCall, TV32, TypeOK
  <2>33. TV33'
    BY DEF HostCall, TV33, TypeOK
  <2>34. TV34'
    BY DEF HostCall, TV34, TypeOK
  <2>35. TV35'
    BY DEF HostCall, TV35, TypeOK
  <2>36. G1'
    BY DEF HostCall, G1, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>37. G2'
    BY DEF HostCall, G2, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>38. G3'
    BY DEF HostCall, G3, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>39. G4'
    BY DEF HostCall, G4, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>40. G5'
    BY DEF HostCall, G5, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>41. G6'
    BY DEF HostCall, G6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>42. G7'
    BY DEF HostCall, G7, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>43. G8'
    BY DEF HostCall, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
  <2>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
    <3>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
      OBVIOUS
    <3>1. L1(j)'
      BY <3>0 DEF HostCall, L1, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>2. L2(j)'
      BY <3>0 DEF HostCall, L2, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>3. L3(j)'
      BY <3>0 DEF HostCall, L3, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>4. L4(j)'
      BY <3>0 DEF HostCall, L4, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>5. L5(j)'
      BY <3>0 DEF HostCall, L5, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>6. L6(j)'
      BY <3>0 DEF HostCall, L6, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>7. L7(j)'
      BY <3>0 DEF HostCall, L7, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>8. L8(j)'
      BY <3>0 DEF HostCall, L8, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>9. L9(j)'
      BY <3>0 DEF HostCall, L9, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>10. L10(j)'
      BY <3>0 DEF HostCall, L10, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>11. L11(j)'
      BY <3>0 DEF HostCall, L11, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>12. L12(j)'
      BY <3>0 DEF HostCall, L12, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>13. L13(j)'
      BY <3>0 DEF HostCall, L13, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>14. L14(j)'
      BY <3>0 DEF HostCall, L14, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>15. L15(j)'
      BY <3>0 DEF HostCall, L15, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>16. L16(j)'
      BY <3>0 DEF HostCall, L16, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>17. L17(j)'
      BY <3>0 DEF HostCall, L17, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>18. L18(j)'
      BY <3>0 DEF HostCall, L18, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>19. L19(j)'
      BY <3>0 DEF HostCall, L19, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>20. L20(j)'
      BY <3>0 DEF HostCall, L20, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>21. L21(j)'
      BY <3>0 DEF HostCall, L21, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>22. L22(j)'
      BY <3>0 DEF HostCall, L22, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>23. L23(j)'
      BY <3>0 DEF HostCall, L23, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>24. L24(j)'
      BY <3>0 DEF HostCall, L24, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>25. L25(j)'
      BY <3>0 DEF HostCall, L25, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>26. L26(j)'
      BY <3>0 DEF HostCall, L26, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>27. L27(j)'
      BY <3>0 DEF HostCall, L27, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>28. L28(j)'
      BY <3>0 DEF HostCall, L28, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>29. L29(j)'
      BY <3>0 DEF HostCall, L29, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>30. L30(j)'
      BY <3>0 DEF HostCall, L30, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>31. L31(j)'
      BY <3>0 DEF HostCall, L31, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>32. L32(j)'
      BY <3>0 DEF HostCall, L32, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>33. L33(j)'
      BY <3>0 DEF HostCall, L33, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>34. L34(j)'
      BY <3>0 DEF HostCall, L34, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>35. L35(j)'
      BY <3>0 DEF HostCall, L35, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>36. L36(j)'
      BY <3>0 DEF HostCall, L36, LinkInv, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable
    <3>. QED
      BY <3>1, <3>2, <3>3, <3>4, <3>5, <3>6, <3>7, <3>8, <3>9, <3>10, <3>11, <3>12, <3>13, <3>14, <3>15, <3>16, <3>17, <3>18, <3>19, <3>20, <3>21, <3>22, <3>23, <3>24, <3>25, <3>26, <3>27, <3>28, <3>29, <3>30, <3>31, <3>32, <3>33, <3>34, <3>35, <3>36 DEF LinkInv
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6, <2>7, <2>8, <2>9, <2>10, <2>11, <2>12, <2>13, <2>14, <2>15, <2>16, <2>17, <2>18, <2>19, <2>20, <2>21, <2>22, <2>23, <2>24, <2>25, <2>26, <2>27, <2>28, <2>29, <2>30, <2>31, <2>32, <2>33, <2>34, <2>35, <2>36, <2>37, <2>38, <2>39, <2>40, <2>41, <2>42, <2>43, <2>44 DEF IndInv, IndRest, TypeOK
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6, <1>7, <1>8, <1>9, <1>10, <1>11, <1>12, <1>13, <1>14, <1>15, <1>16, <1>17, <1>18, <1>19, <1>20 DEF Next

THEOREM IndInvSafe == IndInv => Safety
  BY DEF IndInv, IndRest, TypeOK, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, G1, G2, G3, G4, G5, G6, G7, G8, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Answers, Held, Done, MayCall, SawNewWritable, Safety, OffsetIsTaken, HandedIsGiven, OneCall, BlockedOwed, CloseOnce, NothingOnFreed

THEOREM SpecIndInv == Spec => []IndInv
  BY InitIndInv, StepIndInv, PTL DEF Spec

====
