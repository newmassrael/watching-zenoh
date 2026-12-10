------------------------------- MODULE ApiService -------------------------------
(***************************************************************************)
(* What a program written to the zenoh API may rely on of one session (SCE *)
(* ADR 0115, D1): the promise every preset of wz keeps, and no mechanism.  *)
(* No route, frame, queue, table, task or lease is in it. PicoApiService   *)
(* refines it, and so do wz's promises past it (WzApiService, WzApi), each *)
(* with its own clause beside it.                                          *)
(*                                                                         *)
(* The session whose callbacks run is the session of this module: its      *)
(* subscribers, liveliness subscribers, queryables and gets. Publishers    *)
(* and tokens may be of any session, this one among them, and the link     *)
(* between the sessions is environment.                                    *)
(*                                                                         *)
(* SESSION. A subscriber, a queryable, a liveliness subscriber or a get is *)
(* declared on an open session. Closing it ends every one it holds and     *)
(* every get still waiting.                                                *)
(*                                                                         *)
(* GONE. No callback runs for a subscriber, a queryable or a liveliness    *)
(* subscriber that is gone, nor for a get that ended.                      *)
(*                                                                         *)
(* SAMPLES. A subscriber is given a sample put on a key its key expression *)
(* intersects, each sample at most once, and the samples of one publisher  *)
(* on one channel (reliable or best effort) in the order they were put. A  *)
(* reliable sample put with congestion control BLOCK while the link holds, *)
(* to a subscriber not gone, is DUE to it until it is given or the link is *)
(* lost: no later sample of its publisher on its channel is given before   *)
(* it.                                                                     *)
(*                                                                         *)
(* QUERIES. At the session of the queryables a get reaches, the query is   *)
(* refused whole or answered as QueryFinalService states, a queryable's    *)
(* callback running only while it is declared. The querier is given only   *)
(* replies that were sent, and its get ends once.                          *)
(*                                                                         *)
(* LIVELINESS. A liveliness subscriber is told PUT of a token that is      *)
(* alive while the link holds, and DELETE of one that is not alive or      *)
(* whose link is lost; per token the two alternate.                        *)
(*                                                                         *)
(* THE LINK is environment: it is lost (Break) and restored (Reconnect).   *)
(*                                                                         *)
(* Taken as given:                                                         *)
(*   Nothing: it is what a user may rely on, and names no mechanism.       *)
(***************************************************************************)
EXTENDS Naturals, Sequences

CONSTANTS Pubs,        \* publishers, of any session
          Keys,        \* the keys a sample is put on
          Subs,        \* this session's subscribers; a subscriber in Keys is on that key
          Wild,        \* the subscriber on a key expression every key intersects
          Queries,     \* this session's gets, each a query once it reaches a queryable
          Queryables,  \* this session's queryables
          Tokens,      \* liveliness tokens, of any session
          LSubs        \* this session's liveliness subscribers

VARIABLES session,  \* init, open or closed
          linked,   \* the link from this session to the rest holds
          sub,      \* sub[s]: none, declared or gone
          puts,     \* every sample put, in order: its publisher, key and class
          got,      \* got[s]: the samples s was given, in order
          due,      \* due[s]: the reliable BLOCK samples due to s
          qbl,      \* qbl[q]: none, declared or gone
          phase, called, wire, \* QueryFinalService's, of each query
          get,      \* get[g]: none, pending or ended
          rcvd,     \* rcvd[g]: the replies g's querier was given
          tok,      \* tok[t]: none, alive or gone
          lsub,     \* lsub[l]: none, declared or gone
          last      \* last[<<l, t>>]: what l was last told of t: none, put or del

QF == INSTANCE QueryFinalService

samplesV == <<sub, puts, got, due>>
queryV == <<qbl, phase, called, wire, get, rcvd>>
livV == <<tok, lsub, last>>
vars == <<session, linked, samplesV, queryV, livV>>

Classes == {"reliable_block", "reliable_drop", "best_effort"}
ChannelOf(c) == IF c = "best_effort" THEN "best_effort" ELSE "reliable"
Intersects(k, s) == s = Wild \/ s = k
Gone(f) == [e \in DOMAIN f |-> IF f[e] = "declared" THEN "gone" ELSE f[e]]
IsReply(e) == e = "reply"
Replies(w) == Len(SelectSeq(w, IsReply))
Given(s) == {got[s][n] : n \in 1..Len(got[s])}
\* Samples j and i are of one publisher on one channel.
SameWay(j, i) == /\ puts[j].pub = puts[i].pub
                 /\ ChannelOf(puts[j].cls) = ChannelOf(puts[i].cls)

Init == /\ session = "init"
        /\ linked = TRUE
        /\ sub = [s \in Subs |-> "none"]
        /\ puts = <<>>
        /\ got = [s \in Subs |-> <<>>]
        /\ due = [s \in Subs |-> {}]
        /\ qbl = [q \in Queryables |-> "none"]
        /\ QF!Init
        /\ get = [g \in Queries |-> "none"]
        /\ rcvd = [g \in Queries |-> 0]
        /\ tok = [t \in Tokens |-> "none"]
        /\ lsub = [l \in LSubs |-> "none"]
        /\ last = [x \in LSubs \X Tokens |-> "none"]

(* The session and the link *)

Open == /\ session = "init" /\ session' = "open"
        /\ UNCHANGED <<linked, samplesV, queryV, livV>>

Close == /\ session = "open" /\ session' = "closed"
         /\ sub' = Gone(sub) /\ qbl' = Gone(qbl) /\ lsub' = Gone(lsub)
         /\ get' = [g \in Queries |-> IF get[g] = "pending" THEN "ended" ELSE get[g]]
         /\ UNCHANGED <<linked, puts, got, due, phase, called, wire, rcvd, tok, last>>

\* A link lost may lose every sample in flight: nothing is due after it.
Break == /\ linked /\ linked' = FALSE
         /\ due' = [s \in Subs |-> {}]
         /\ UNCHANGED <<session, sub, puts, got, queryV, livV>>

Reconnect == /\ ~linked /\ linked' = TRUE
             /\ UNCHANGED <<session, samplesV, queryV, livV>>

(* Samples *)

DeclareSub(s) == /\ session = "open" /\ sub[s] = "none"
                 /\ sub' = [sub EXCEPT ![s] = "declared"]
                 /\ UNCHANGED <<session, linked, puts, got, due, queryV, livV>>

UndeclareSub(s) == /\ sub[s] = "declared"
                   /\ sub' = [sub EXCEPT ![s] = "gone"]
                   /\ UNCHANGED <<session, linked, puts, got, due, queryV, livV>>

\* A sample is put; a reliable BLOCK one put while the link holds is due to every subscriber
\* not gone whose key expression intersects its key.
Put(p, k, c) ==
    /\ puts' = Append(puts, [pub |-> p, key |-> k, cls |-> c])
    /\ due' = [s \in Subs |->
                 IF c = "reliable_block" /\ linked /\ Intersects(k, s) /\ sub[s] # "gone"
                 THEN due[s] \cup {Len(puts) + 1}
                 ELSE due[s]]
    /\ UNCHANGED <<session, linked, sub, got, queryV, livV>>

\* Subscriber s is given sample i: while declared, on a key it intersects, once, after the
\* earlier samples of its publisher and channel it was given, and before none due to it.
Deliver(s, i) ==
    /\ sub[s] = "declared"
    /\ Intersects(puts[i].key, s)
    /\ i \notin Given(s)
    /\ \A j \in Given(s) : SameWay(j, i) => j < i
    /\ \A j \in due[s] : SameWay(j, i) => i <= j
    /\ got' = [got EXCEPT ![s] = Append(@, i)]
    /\ due' = [due EXCEPT ![s] = @ \ {i}]
    /\ UNCHANGED <<session, linked, sub, puts, queryV, livV>>

(* Queries: the querier's get and, at the queryables' session, QueryFinalService *)

Issue(g) == /\ session = "open" /\ get[g] = "none"
            /\ get' = [get EXCEPT ![g] = "pending"]
            /\ UNCHANGED <<session, linked, samplesV, qbl, phase, called, wire, rcvd, livV>>

DeclareQbl(q) == /\ session = "open" /\ qbl[q] = "none"
                 /\ qbl' = [qbl EXCEPT ![q] = "declared"]
                 /\ UNCHANGED <<session, linked, samplesV, phase, called, wire, get, rcvd, livV>>

UndeclareQbl(q) == /\ qbl[q] = "declared"
                   /\ qbl' = [qbl EXCEPT ![q] = "gone"]
                   /\ UNCHANGED <<session, linked, samplesV, phase, called, wire, get, rcvd, livV>>

QArrive(r) == QF!Arrive(r) /\ UNCHANGED <<session, linked, samplesV, qbl, get, rcvd, livV>>
QRefuse(r) == QF!Refuse(r) /\ UNCHANGED <<session, linked, samplesV, qbl, get, rcvd, livV>>
QCall(r, q) == /\ qbl[q] = "declared" /\ QF!Call(r, q)
               /\ UNCHANGED <<session, linked, samplesV, qbl, get, rcvd, livV>>
QReply(r) == QF!Reply(r) /\ UNCHANGED <<session, linked, samplesV, qbl, get, rcvd, livV>>
QFinish(r) == QF!Finish(r) /\ UNCHANGED <<session, linked, samplesV, qbl, get, rcvd, livV>>

\* The querier is given a reply that was sent, while its get waits.
Receive(g) == /\ get[g] = "pending" /\ rcvd[g] < Replies(wire[g])
              /\ rcvd' = [rcvd EXCEPT ![g] = @ + 1]
              /\ UNCHANGED <<session, linked, samplesV, qbl, phase, called, wire, get, livV>>

\* A get ends, once: at its Final or at its timeout.
End(g) == /\ get[g] = "pending"
          /\ get' = [get EXCEPT ![g] = "ended"]
          /\ UNCHANGED <<session, linked, samplesV, qbl, phase, called, wire, rcvd, livV>>

(* Liveliness *)

DeclareTok(t) == /\ tok[t] = "none"
                 /\ tok' = [tok EXCEPT ![t] = "alive"]
                 /\ UNCHANGED <<session, linked, samplesV, queryV, lsub, last>>

UndeclareTok(t) == /\ tok[t] = "alive"
                   /\ tok' = [tok EXCEPT ![t] = "gone"]
                   /\ UNCHANGED <<session, linked, samplesV, queryV, lsub, last>>

DeclareLSub(l) == /\ session = "open" /\ lsub[l] = "none"
                  /\ lsub' = [lsub EXCEPT ![l] = "declared"]
                  /\ UNCHANGED <<session, linked, samplesV, queryV, tok, last>>

UndeclareLSub(l) == /\ lsub[l] = "declared"
                    /\ lsub' = [lsub EXCEPT ![l] = "gone"]
                    /\ UNCHANGED <<session, linked, samplesV, queryV, tok, last>>

\* Every declared liveliness subscriber is told of t what it was not last told: PUT of a token
\* alive while the link holds, DELETE of one that is not.
Tell(t, kind) ==
    /\ kind = "put" <=> (tok[t] = "alive" /\ linked)
    /\ \A l \in LSubs : lsub[l] = "declared" => last[<<l, t>>] # kind
    /\ last' = [x \in LSubs \X Tokens |->
                  IF x[2] = t /\ lsub[x[1]] = "declared" THEN kind ELSE last[x]]
    /\ UNCHANGED <<session, linked, samplesV, queryV, tok, lsub>>

Next == \/ Open \/ Close \/ Break \/ Reconnect
        \/ \E p \in Pubs, k \in Keys, c \in Classes : Put(p, k, c)
        \/ \E s \in Subs : \/ DeclareSub(s) \/ UndeclareSub(s)
                           \/ \E i \in 1..Len(puts) : Deliver(s, i)
        \/ \E q \in Queryables : DeclareQbl(q) \/ UndeclareQbl(q)
        \/ \E r \in Queries :
              \/ Issue(r) \/ QArrive(r) \/ QRefuse(r) \/ QReply(r) \/ QFinish(r)
              \/ Receive(r) \/ End(r)
              \/ \E q \in Queryables : QCall(r, q)
        \/ \E t \in Tokens : \/ DeclareTok(t) \/ UndeclareTok(t)
                             \/ \E kind \in {"put", "del"} : Tell(t, kind)
        \/ \E l \in LSubs : DeclareLSub(l) \/ UndeclareLSub(l)

Spec == Init /\ [][Next]_vars

=============================================================================
