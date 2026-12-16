---- MODULE AppTransportRefStepCoopSendAnswered ----
(***************************************************************************)
(* CoopSendAnswered keeps RefInv, and is a step of the promise or leaves its    *)
(* mapped state as it was.                                                 *)
(* Each SMT obligation is bounded by a deterministic z3 rlimit budget,     *)
(* USE SMTT("r10") below (30,000,000), never by a wall-clock timeout.      *)
(***************************************************************************)
EXTENDS AppTransportProofBase

USE SMTT("r10")

THEOREM RefInvStepCoopSendAnswered == ASSUME IndInv, RefInv, NEW w \in Writers, CoopSendAnswered(w) PROVE RefInv'
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1> DEFINE t == tk[w]
            ll == t.l
<1>0. t.ph = "back" /\ ll \in Links /\ OnLink(w, ll) /\ t.ans # "none"
  BY DEF CoopSendAnswered, G1, G4, OnLink
<1>p. tk' = [tk EXCEPT ![w] = [t EXCEPT !.ph = "heard"]]
  BY DEF CoopSendAnswered
<1>q. \A v \in Writers : tk'[v] = IF v = w THEN [t EXCEPT !.ph = "heard"] ELSE tk[v]
  BY <1>p DEF TypeOK, TV22
<1>r. \A v \in Writers, i \in Links : OnLink(v, i)' <=> (v # w /\ OnLink(v, i))
  BY <1>q, <1>0, Assumptions DEF OnLink, TypeOK, TV22, Ticket
<1>s. \A i \in Links : SendHeld(i)' <=> (i # ll /\ SendHeld(i))
  <2>1. \A v \in Writers : OnLink(v, ll) => v = w
    BY <1>0 DEF G3
  <2>2. \A i \in Links : (\E v \in Writers : v # w /\ OnLink(v, i))
                            <=> (i # ll /\ \E v \in Writers : OnLink(v, i))
    BY <2>1, <1>0 DEF OnLink
  <2>. QED
    BY <1>r, <2>2 DEF SendHeld
<1>t. \A i \in Links : (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)' <=> (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)
  BY <1>q, <1>0 DEF TypeOK, TV22, Ticket
<1>u. \A i \in Links : /\ ProgramBusy(i)' <=> ProgramBusy(i)
                       /\ Busy(i)' <=> (IF i = ll THEN openOut[i] \/ openAns[i] # "none"
                                                       \/ HostHolds(i) \/ closeOut[i] \/ drainOut[i]
                                        ELSE Busy(i))
                       /\ HostHolds(i)' <=> HostHolds(i)
  BY <1>s, <1>t DEF CoopSendAnswered, ProgramBusy, Busy, HostHolds
<1>v. SendHeld(ll) /\ ~HostHolds(ll) /\ ~closeOut[ll] /\ ~drainOut[ll] /\ openAns[ll] = "none"
      /\ ~openOut[ll] /\ sending[ll] /\ tcalls[ll] = 1
  BY <1>0 DEF SendHeld, LinkInv, L1, L3, L4, L5, L8, Busy
<1>b. PICK L \in Links : L = ll
  BY <1>0
<1>e. /\ tk[w] \in Ticket /\ m[L] # "Blocked" /\ sinceBegin[L] = writableSince[L]
      /\ (tk[w].ans # "block" => ~blockedAns[L])
      /\ (fatal[L] /\ m[L] = "Open" => (tk[w].ans \in {"closed", "failed"} \/ (tk[w].ans = "took" /\ L \in Datagram /\ tk[w].k < tk[w].n)))
      /\ (m[L] = "Open" => ~freed[L])
  <2>1. OnLink(w, L) /\ SendHeld(L)
    BY <1>b, <1>0, <1>v
  <2>2. L16(L) /\ L33(L)
    BY DEF LinkInv
  <2>3. R3(L) /\ R4(L) /\ R6(L)
    BY DEF RefInv
  <2>4. tk[w] \in Ticket
    BY DEF TV22
  <2>5. m[L] # "Blocked"
    BY <2>1, <2>2 DEF L16
  <2>6. sinceBegin[L] = writableSince[L]
    BY <2>3 DEF R3
  <2>7. tk[w].ans # "block" => ~blockedAns[L]
    BY <2>1, <2>3 DEF R4
  <2>8. fatal[L] /\ m[L] = "Open" => (tk[w].ans \in {"closed", "failed"} \/ (tk[w].ans = "took" /\ L \in Datagram /\ tk[w].k < tk[w].n))
    BY <2>1, <2>3 DEF R6
  <2>9. m[L] = "Open" => ~freed[L]
    BY <2>2 DEF L33, Ended
  <2>. QED
    BY <2>4, <2>5, <2>6, <2>7, <2>8, <2>9
<1>f. \A j \in Links : j # L => m'[j] = m[j]
  <2>1. \/ m' = m
        \/ m' = [m EXCEPT ![ll] = "Closed"]
        \/ m' = [m EXCEPT ![ll] = "Blocked"]
    BY DEF CoopSendAnswered
  <2>. QED
    BY <2>1, <1>b DEF TV1
<1>1. CASE m[L] = "Open" /\ (tk[w].ans \in {"closed", "failed"} \/ (tk[w].ans = "took" /\ L \in Datagram /\ tk[w].k < tk[w].n))
  <2>0. m'[L] = "Closed"
    <3>1. ~freed[ll] /\ m[ll] = "Open" /\ m[ll] \notin Gone
      BY <1>b, <1>e, <1>1 DEF Gone
    <3>2. m' = [m EXCEPT ![ll] = "Closed"]
      <4>1. CASE tk[w].ans \in {"closed", "failed"}
        BY <4>1, <3>1 DEF CoopSendAnswered
      <4>2. CASE tk[w].ans = "took" /\ L \in Datagram /\ tk[w].k < tk[w].n
        BY <4>2, <3>1, <1>b DEF CoopSendAnswered
      <4>. QED
        BY <1>1, <4>1, <4>2
    <3>. QED
      BY <3>2, <1>b DEF TV1
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>b, <1>e, <1>f, <2>0, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>1 DEF CoopSendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    <3> SUFFICES ASSUME fatal'[j], m'[j] \in {"Open", "Blocked"} PROVE SendHeld(j)'
      BY DEF R2
    <3>0. fatal' = fatal
      BY DEF CoopSendAnswered
    <3>1. CASE j = L
      <4>1. ~(fatal[L] /\ m'[L] \in {"Open", "Blocked"})
        BY <1>1, <2>0, <1>e
      <4>. QED
        BY <4>1, <3>0, <3>1
    <3>2. CASE j # L
      <4>1. m'[j] = m[j] /\ (SendHeld(j)' <=> SendHeld(j))
        BY <3>2, <1>f, <1>s, <1>b
      <4>. QED
        BY <4>1, <3>0 DEF RefInv, R2
    <3>. QED
      BY <3>1, <3>2
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>b, <1>e, <1>f, <2>0, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>1 DEF CoopSendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>b, <1>e, <1>f, <2>0, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>1 DEF CoopSendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    <3> SUFFICES ASSUME m'[j] = "Open", ~SendHeld(j)', blockedAns'[j] PROVE writableSince'[j]
      BY DEF R5
    <3>0. blockedAns' = blockedAns /\ writableSince' = writableSince
      BY DEF CoopSendAnswered
    <3>1. CASE j = L
      <4>1. m[L] = "Open" /\ (tk[w].ans # "block" \/ sinceBegin[L])
        BY <3>1, <1>1, <2>0
      <4>. QED
        BY <4>1, <3>0, <3>1, <1>e
    <3>2. CASE j # L
      <4>1. m'[j] = m[j] /\ (SendHeld(j)' <=> SendHeld(j))
        BY <3>2, <1>f, <1>s, <1>b
      <4>. QED
        BY <4>1, <3>0 DEF RefInv, R5
    <3>. QED
      BY <3>1, <3>2
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>b, <1>e, <1>f, <2>0, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>1 DEF CoopSendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>2. CASE m[L] = "Open" /\ tk[w].ans = "block" /\ ~sinceBegin[L]
  <2>0. m'[L] = "Blocked"
    <3>1. ~freed[ll] /\ m[ll] = "Open" /\ m[ll] \notin Gone
      BY <1>b, <1>e, <1>2 DEF Gone
    <3>2. ~SawNewWritable(ll, t)
      BY <1>b, <1>2 DEF SawNewWritable
    <3>3. m' = [m EXCEPT ![ll] = "Blocked"]
      BY <3>1, <3>2, <1>2 DEF CoopSendAnswered
    <3>. QED
      BY <3>3, <1>b DEF TV1
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>b, <1>e, <1>f, <2>0, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>2 DEF CoopSendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    <3> SUFFICES ASSUME fatal'[j], m'[j] \in {"Open", "Blocked"} PROVE SendHeld(j)'
      BY DEF R2
    <3>0. fatal' = fatal
      BY DEF CoopSendAnswered
    <3>1. CASE j = L
      <4>1. ~(fatal[L] /\ m'[L] \in {"Open", "Blocked"})
        BY <1>2, <2>0, <1>e
      <4>. QED
        BY <4>1, <3>0, <3>1
    <3>2. CASE j # L
      <4>1. m'[j] = m[j] /\ (SendHeld(j)' <=> SendHeld(j))
        BY <3>2, <1>f, <1>s, <1>b
      <4>. QED
        BY <4>1, <3>0 DEF RefInv, R2
    <3>. QED
      BY <3>1, <3>2
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>b, <1>e, <1>f, <2>0, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>2 DEF CoopSendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>b, <1>e, <1>f, <2>0, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>2 DEF CoopSendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    <3> SUFFICES ASSUME m'[j] = "Open", ~SendHeld(j)', blockedAns'[j] PROVE writableSince'[j]
      BY DEF R5
    <3>0. blockedAns' = blockedAns /\ writableSince' = writableSince
      BY DEF CoopSendAnswered
    <3>1. CASE j = L
      <4>1. m[L] = "Open" /\ (tk[w].ans # "block" \/ sinceBegin[L])
        BY <3>1, <1>2, <2>0
      <4>. QED
        BY <4>1, <3>0, <3>1, <1>e
    <3>2. CASE j # L
      <4>1. m'[j] = m[j] /\ (SendHeld(j)' <=> SendHeld(j))
        BY <3>2, <1>f, <1>s, <1>b
      <4>. QED
        BY <4>1, <3>0 DEF RefInv, R5
    <3>. QED
      BY <3>1, <3>2
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>b, <1>e, <1>f, <2>0, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>2 DEF CoopSendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>3. CASE ~(m[L] = "Open" /\ (tk[w].ans \in {"closed", "failed"} \/ (tk[w].ans = "took" /\ L \in Datagram /\ tk[w].k < tk[w].n))) /\ ~(m[L] = "Open" /\ tk[w].ans = "block" /\ ~sinceBegin[L])
  <2>0. m'[L] = m[L]
    BY <1>b, <1>e, <1>3 DEF CoopSendAnswered, TV1, SawNewWritable
  <2>1. ASSUME NEW j \in Links PROVE R1(j)'
    BY <1>b, <1>e, <1>f, <2>0, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>3 DEF CoopSendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>2. ASSUME NEW j \in Links PROVE R2(j)'
    <3> SUFFICES ASSUME fatal'[j], m'[j] \in {"Open", "Blocked"} PROVE SendHeld(j)'
      BY DEF R2
    <3>0. fatal' = fatal
      BY DEF CoopSendAnswered
    <3>1. CASE j = L
      <4>1. ~(fatal[L] /\ m'[L] \in {"Open", "Blocked"})
        BY <1>3, <2>0, <1>e
      <4>. QED
        BY <4>1, <3>0, <3>1
    <3>2. CASE j # L
      <4>1. m'[j] = m[j] /\ (SendHeld(j)' <=> SendHeld(j))
        BY <3>2, <1>f, <1>s, <1>b
      <4>. QED
        BY <4>1, <3>0 DEF RefInv, R2
    <3>. QED
      BY <3>1, <3>2
  <2>3. ASSUME NEW j \in Links PROVE R3(j)'
    BY <1>b, <1>e, <1>f, <2>0, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>3 DEF CoopSendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>4. ASSUME NEW j \in Links PROVE R4(j)'
    BY <1>b, <1>e, <1>f, <2>0, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>3 DEF CoopSendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>5. ASSUME NEW j \in Links PROVE R5(j)'
    <3> SUFFICES ASSUME m'[j] = "Open", ~SendHeld(j)', blockedAns'[j] PROVE writableSince'[j]
      BY DEF R5
    <3>0. blockedAns' = blockedAns /\ writableSince' = writableSince
      BY DEF CoopSendAnswered
    <3>1. CASE j = L
      <4>1. m[L] = "Open" /\ (tk[w].ans # "block" \/ sinceBegin[L])
        BY <3>1, <1>3, <2>0
      <4>. QED
        BY <4>1, <3>0, <3>1, <1>e
    <3>2. CASE j # L
      <4>1. m'[j] = m[j] /\ (SendHeld(j)' <=> SendHeld(j))
        BY <3>2, <1>f, <1>s, <1>b
      <4>. QED
        BY <4>1, <3>0 DEF RefInv, R5
    <3>. QED
      BY <3>1, <3>2
  <2>6. ASSUME NEW j \in Links PROVE R6(j)'
    BY <1>b, <1>e, <1>f, <2>0, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>3 DEF CoopSendAnswered, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>. QED
    BY <2>1, <2>2, <2>3, <2>4, <2>5, <2>6 DEF RefInv
<1>. QED
  BY <1>1, <1>2, <1>3

THEOREM RefStepCoopSendAnswered == ASSUME IndInv, RefInv, NEW w \in Writers, CoopSendAnswered(w) PROVE [S!Next]_S!vars
<1> USE Assumptions DEF PartsIn, IndInv, IndRest, TypeOK
<1> DEFINE t == tk[w]
            ll == t.l
<1>0. t.ph = "back" /\ ll \in Links /\ OnLink(w, ll) /\ t.ans # "none"
  BY DEF CoopSendAnswered, G1, G4, OnLink
<1>p. tk' = [tk EXCEPT ![w] = [t EXCEPT !.ph = "heard"]]
  BY DEF CoopSendAnswered
<1>q. \A v \in Writers : tk'[v] = IF v = w THEN [t EXCEPT !.ph = "heard"] ELSE tk[v]
  BY <1>p DEF TypeOK, TV22
<1>r. \A v \in Writers, i \in Links : OnLink(v, i)' <=> (v # w /\ OnLink(v, i))
  BY <1>q, <1>0, Assumptions DEF OnLink, TypeOK, TV22, Ticket
<1>s. \A i \in Links : SendHeld(i)' <=> (i # ll /\ SendHeld(i))
  <2>1. \A v \in Writers : OnLink(v, ll) => v = w
    BY <1>0 DEF G3
  <2>2. \A i \in Links : (\E v \in Writers : v # w /\ OnLink(v, i))
                            <=> (i # ll /\ \E v \in Writers : OnLink(v, i))
    BY <2>1, <1>0 DEF OnLink
  <2>. QED
    BY <1>r, <2>2 DEF SendHeld
<1>t. \A i \in Links : (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)' <=> (\E v \in Writers : tk[v].ph = "out" /\ tk[v].l = i)
  BY <1>q, <1>0 DEF TypeOK, TV22, Ticket
<1>u. \A i \in Links : /\ ProgramBusy(i)' <=> ProgramBusy(i)
                       /\ Busy(i)' <=> (IF i = ll THEN openOut[i] \/ openAns[i] # "none"
                                                       \/ HostHolds(i) \/ closeOut[i] \/ drainOut[i]
                                        ELSE Busy(i))
                       /\ HostHolds(i)' <=> HostHolds(i)
  BY <1>s, <1>t DEF CoopSendAnswered, ProgramBusy, Busy, HostHolds
<1>v. SendHeld(ll) /\ ~HostHolds(ll) /\ ~closeOut[ll] /\ ~drainOut[ll] /\ openAns[ll] = "none"
      /\ ~openOut[ll] /\ sending[ll] /\ tcalls[ll] = 1
  BY <1>0 DEF SendHeld, LinkInv, L1, L3, L4, L5, L8, Busy
<1>b. PICK L \in Links : L = ll
  BY <1>0
<1>fr. \A j \in Links : j # L =>
          (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j)
           /\ closeCalls'[j] = closeCalls[j])
  <2> SUFFICES ASSUME NEW j \in Links, j # L
               PROVE  StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j)
                      /\ closeCalls'[j] = closeCalls[j]
    OBVIOUS
  <2>1. m'[j] = m[j] /\ freed'[j] = freed[j]
    BY <1>b, <1>0 DEF CoopSendAnswered, TV1, TV3
  <2>2. /\ released' = released /\ closeDue' = closeDue /\ drainDue' = drainDue
        /\ closeOut' = closeOut /\ drainOut' = drainOut /\ openOut' = openOut
        /\ hostPh' = hostPh /\ hostL' = hostL /\ closeCalls' = closeCalls
    BY DEF CoopSendAnswered
  <2>. QED
    BY <2>1, <2>2, <1>t DEF StOf, CallOf, DrainOwedOf
<1>1. CASE ~freed[L] /\ m[L] = "Open" /\ ((tk[w].ans = "took" /\ L \in Datagram /\ tk[w].k < tk[w].n) \/ tk[w].ans \in {"closed", "failed"})
  <2>1. StOf(L) = "up" /\ StOf(L)' = "gone" /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
    BY <1>b, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>1 DEF CoopSendAnswered, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>2. \A j \in Links : j # L =>
      (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>fr
  <2>3. AbsSt' = [AbsSt EXCEPT ![L] = "gone"]
    BY <2>1, <2>2 DEF AbsSt
  <2>4. AbsCall' = AbsCall
    BY <2>1, <2>2 DEF AbsCall
  <2>5. AbsDrainOwed' = AbsDrainOwed
    BY <2>1, <2>2 DEF AbsDrainOwed
  <2>6. AbsCloseCalled' = AbsCloseCalled
    BY <1>b, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>1 DEF CoopSendAnswered, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. S!Gone(L)
    BY <1>b, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>1, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF CoopSendAnswered, S!Gone
  <2>. QED
    BY <2>8 DEF S!Next
<1>2. CASE ~(~freed[L] /\ m[L] = "Open" /\ ((tk[w].ans = "took" /\ L \in Datagram /\ tk[w].k < tk[w].n) \/ tk[w].ans \in {"closed", "failed"}))
  <2>1. StOf(L)' = StOf(L) /\ CallOf(L)' = CallOf(L) /\ DrainOwedOf(L)' = DrainOwedOf(L)
    BY <1>b, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>2 DEF CoopSendAnswered, StOf, CallOf, DrainOwedOf, TV1, TV2, TV3, TV4, TV5, TV6, TV7, TV8, TV9, TV10, TV11, TV12, TV13, TV14, TV15, TV16, TV17, TV18, TV19, TV20, TV21, TV22, TV23, TV24, TV25, TV26, TV27, TV28, TV29, TV30, TV31, TV32, TV33, TV34, TV35, TV36, TV37, G1, G2, G3, G4, G5, G6, G7, G8, G9, G10, G11, G12, LinkInv, L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14, L15, L16, L17, L18, L19, L20, L21, L22, L23, L24, L25, L26, L27, L28, L29, L30, L31, L32, L33, L34, L35, L36, L37, L38, L39, L40, L41, L42, L43, RefInv, R1, R2, R3, R4, R5, R6, Busy, SendHeld, HostHolds, ProgramBusy, OnLink, IdleTicket, Ticket, Machine, Gone, Ended, EndOf, Answers, Held, Done, MayCall, SawNewWritable, Named, Lends
  <2>2. \A j \in Links : j # L =>
      (StOf(j)' = StOf(j) /\ CallOf(j)' = CallOf(j) /\ DrainOwedOf(j)' = DrainOwedOf(j) /\ closeCalls'[j] = closeCalls[j])
    BY <1>fr
  <2>3. AbsSt' = AbsSt
    BY <2>1, <2>2 DEF AbsSt
  <2>4. AbsCall' = AbsCall
    BY <2>1, <2>2 DEF AbsCall
  <2>5. AbsDrainOwed' = AbsDrainOwed
    BY <2>1, <2>2 DEF AbsDrainOwed
  <2>6. AbsCloseCalled' = AbsCloseCalled
    BY <1>b, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>2 DEF CoopSendAnswered, AbsCloseCalled
  <2>7. /\ AbsSt[L] = StOf(L) /\ AbsCall[L] = CallOf(L) /\ AbsCloseCalled[L] = (closeCalls[L] > 0)
    /\ AbsDrainOwed[L] = DrainOwedOf(L)
    BY DEF AbsSt, AbsCall, AbsCloseCalled, AbsDrainOwed
  <2>8. UNCHANGED S!vars
    BY <1>b, <1>0, <1>p, <1>q, <1>r, <1>s, <1>t, <1>u, <1>v, <1>2, <2>1, <2>3, <2>4, <2>5, <2>6, <2>7 DEF CoopSendAnswered, S!vars
  <2>. QED
    BY <2>8 DEF S!vars
<1>. QED
  BY <1>1, <1>2
====
