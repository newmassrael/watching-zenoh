---- MODULE AppTransportRefStepLend ----
(***************************************************************************)
(* Lend keeps RefInv and leaves the promise's mapped state as it was.       *)
(* Each SMT obligation is bounded by a deterministic z3 rlimit budget,     *)
(* USE SMTT("r10") below (30,000,000), never by a wall-clock timeout.      *)
(***************************************************************************)
EXTENDS AppTransportProofBase

USE SMTT("r10")

THEOREM RefInvStepLend == ASSUME IndInv, RefInv, NEW w \in Writers, NEW l \in Links, Lend(w, l) PROVE RefInv'
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1>0. tk[w] = IdleTicket
  BY DEF Lend, G2
<1>p. PICK n \in 1..(wanted[l] - off[l]) : tk' = [tk EXCEPT ![w] = [ph |-> "lent", l |-> l, seen |-> 0, s |-> off[l], n |-> n, ans |-> "none", k |-> 0]]
  BY DEF Lend
<1>q. \A v \in Writers : tk'[v] = IF v = w THEN [ph |-> "lent", l |-> l, seen |-> 0, s |-> off[l], n |-> n, ans |-> "none", k |-> 0] ELSE tk[v]
  BY <1>p DEF TypeOK, TV22
<1>r. \A v \in Writers, i \in Links : OnLink(v, i)' <=> OnLink(v, i)
  BY <1>q, <1>0 DEF OnLink, IdleTicket
<1>s. \A i \in Links : SendHeld(i)' <=> SendHeld(i)
  BY <1>r DEF SendHeld
<1>t. \A i \in Links : (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)' <=> (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)
  BY <1>q, <1>0 DEF IdleTicket
<1>u. \A i \in Links : /\ ProgramBusy(i)' <=> ProgramBusy(i)
                       /\ Busy(i)' <=> Busy(i)
                       /\ HostHolds(i)' <=> HostHolds(i)
  BY <1>s, <1>t DEF Lend, ProgramBusy, Busy, HostHolds
<1>x. \A v \in Writers, i \in Links : Lends(v, i)' <=> (IF v = w THEN i = l ELSE Lends(v, i))
  BY <1>q, <1>0 DEF Lends, IdleTicket
<1>1. ASSUME NEW j \in Links PROVE R1(j)'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>x DEF Lend, R1, RefInv, TypeOK, TV1, TV22, TV28, TV29, TV30, Ticket, IdleTicket, OnLink, SendHeld, Lends
<1>2. ASSUME NEW j \in Links PROVE R2(j)'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>x DEF Lend, R2, RefInv, TypeOK, TV1, TV22, TV28, TV29, TV30, Ticket, IdleTicket, OnLink, SendHeld, Lends
<1>3. ASSUME NEW j \in Links PROVE R3(j)'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>x DEF Lend, R3, RefInv, TypeOK, TV1, TV22, TV28, TV29, TV30, Ticket, IdleTicket, OnLink, SendHeld, Lends
<1>4. ASSUME NEW j \in Links PROVE R4(j)'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>x DEF Lend, R4, RefInv, TypeOK, TV1, TV22, TV28, TV29, TV30, Ticket, IdleTicket, OnLink, SendHeld, Lends
<1>5. ASSUME NEW j \in Links PROVE R5(j)'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>x DEF Lend, R5, RefInv, TypeOK, TV1, TV22, TV28, TV29, TV30, Ticket, IdleTicket, OnLink, SendHeld, Lends
<1>6. ASSUME NEW j \in Links PROVE R6(j)'
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>x DEF Lend, R6, RefInv, TypeOK, TV1, TV22, TV28, TV29, TV30, Ticket, IdleTicket, OnLink, SendHeld, Lends
<1>. QED
  BY <1>1, <1>2, <1>3, <1>4, <1>5, <1>6 DEF RefInv

THEOREM RefStepLend == ASSUME IndInv, RefInv, NEW w \in Writers, NEW l \in Links, Lend(w, l) PROVE [S!Next]_S!vars
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1>0. tk[w] = IdleTicket
  BY DEF Lend, G2
<1>p. PICK n \in 1..(wanted[l] - off[l]) : tk' = [tk EXCEPT ![w] = [ph |-> "lent", l |-> l, seen |-> 0, s |-> off[l], n |-> n, ans |-> "none", k |-> 0]]
  BY DEF Lend
<1>q. \A v \in Writers : tk'[v] = IF v = w THEN [ph |-> "lent", l |-> l, seen |-> 0, s |-> off[l], n |-> n, ans |-> "none", k |-> 0] ELSE tk[v]
  BY <1>p DEF TypeOK, TV22
<1>r. \A v \in Writers, i \in Links : OnLink(v, i)' <=> OnLink(v, i)
  BY <1>q, <1>0 DEF OnLink, IdleTicket
<1>s. \A i \in Links : SendHeld(i)' <=> SendHeld(i)
  BY <1>r DEF SendHeld
<1>t. \A i \in Links : (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)' <=> (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)
  BY <1>q, <1>0 DEF IdleTicket
<1>u. \A i \in Links : /\ ProgramBusy(i)' <=> ProgramBusy(i)
                       /\ Busy(i)' <=> Busy(i)
                       /\ HostHolds(i)' <=> HostHolds(i)
  BY <1>s, <1>t DEF Lend, ProgramBusy, Busy, HostHolds
<1>x. \A v \in Writers, i \in Links : Lends(v, i)' <=> (IF v = w THEN i = l ELSE Lends(v, i))
  BY <1>q, <1>0 DEF Lends, IdleTicket
<1>b. PICK L \in Links : L = l
  OBVIOUS
<1>1. StOf(L)' = StOf(L) /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>x, <1>b DEF Lend, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, Lends, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named
<1>2. \A j \in Links : j # L =>
      (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>x, <1>b DEF Lend, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G8, IdleTicket, Lends
<1>3. AbsSt' = AbsSt
  BY <1>1, <1>2 DEF AbsSt
<1>4. AbsCall' = AbsCall
  BY <1>1, <1>2 DEF AbsCall
<1>5. AbsDrainOwed' = AbsDrainOwed
  BY <1>1, <1>2 DEF AbsDrainOwed
<1>6. AbsCloseCalled' = AbsCloseCalled
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>x, <1>b DEF Lend, AbsCloseCalled
<1>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
  /\ AbsDrainOwed[L] = DrainOwedOf(L)
  BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
<1>8. UNCHANGED S!vars
  BY <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>x, <1>b, <1>1, <1>3, <1>4, <1>5, <1>6, <1>7 DEF Lend, S!vars
<1>. QED
  BY <1>8 DEF S!vars
====
