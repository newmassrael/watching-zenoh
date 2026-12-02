------------------------- MODULE DeclarationReplicas -------------------------
(***************************************************************************)
(* How a session keeps the promise of DeclarationReplicaService (level 2   *)
(* of SCE ADR 0115, D2): docs/design/d4-declarations-once.md, sections 3.2 *)
(* and 3.3.                                                                *)
(*                                                                         *)
(* The tables are the only state. A change is a delta (one message) put on *)
(* each destination the admit predicate passes: up, synced, and in the     *)
(* row's link set (fan_out). A destination that comes up is unsynced until *)
(* its transfer runs, which puts the whole admitted state on it, the key   *)
(* expressions first, and marks it synced (transfer). A destination that   *)
(* refuses a delta is excluded when Exclusion holds: its link ends, and    *)
(* the peer drops what the session declared to it. Each destination's      *)
(* link is reliable and in order (a channel); the peer applies what it     *)
(* reads in that order.                                                    *)
(*                                                                         *)
(* Each constant that is a part of the protocol can be switched off, and   *)
(* TLC must then find a violation:                                         *)
(*   Synced     a delta waits for the destination's transfer (the synced   *)
(*              factor of the admit predicate);                            *)
(*   KeysFirst  the transfer sends the key expressions before the          *)
(*              entities that name them;                                   *)
(*   Exclusion  a refusing destination is excluded (the switch of the      *)
(*              design's section 4: off in the zenoh-pico preset).         *)
(*                                                                         *)
(* Taken as given:                                                         *)
(*   The session's operations, a link coming up or ending and the          *)
(*     transfer are steps under the session's lock, one at a time; the     *)
(*     peer's reads are the network's.                                     *)
(*   A peer whose session with this one ends drops every declaration of    *)
(*     it, as zenoh does when a transport closes.                          *)
(*   A transfer's refusal ends its link in every form (Down), as           *)
(*     zenoh-pico's reopen clears a transport it could not send over       *)
(*     (vendor/zenoh-pico/src/net/session.c @                              *)
(*     `_z_transport_clear(&s->_tp);`).                                   *)
(***************************************************************************)
EXTENDS FiniteSets, Naturals, Sequences

CONSTANTS Dests, Keys, Ents,
          Narrow,     \* an entity whose link set is one destination
          Narrowed,   \* that destination
          Exclusion,  \* a refusing destination is excluded
          Synced,     \* a delta waits for the destination's transfer
          KeysFirst,  \* the transfer sends key expressions before entities
          MaxOps      \* the bound of the exploration: operations of the session and its links

Rows == Keys \cup Ents

\* Every entity names the one key expression of the exploration.
Names == [e \in Ents |-> CHOOSE k \in Keys : TRUE]

\* The link sets: one entity is limited to one destination, every other row goes everywhere.
Admit == [r \in Rows |-> IF r = Narrow THEN {Narrowed} ELSE Dests]

VARIABLES state,     \* the session's tables: the rows it declares
          up,        \* up[d]: the destination's link is up
          synced,    \* synced[d]: the destination has had its transfer since it came up
          chan,      \* chan[d]: what is sent to the peer behind d and not read yet
          replica,   \* replica[d]: what that peer holds of this session
          dup,       \* a peer was told a row it held
          disorder,  \* a peer was told an entity before the key expression it names
          ops

vars == <<state, up, synced, chan, replica, dup, disorder, ops>>

Valid(s) == \A e \in s \cap Ents : Names[e] \in s

Target(s, d) == {r \in s : d \in Admit[r]}

Toggle(s, r) == IF r \in s THEN s \ {r} ELSE s \cup {r}

\* The admit predicate of fan_out (the design's section 3.2).
Admits(r, d) == up[d] /\ (synced[d] \/ ~Synced) /\ d \in Admit[r]

Init == /\ state = {}
        /\ up = [d \in Dests |-> FALSE]
        /\ synced = [d \in Dests |-> FALSE]
        /\ chan = [d \in Dests |-> <<>>]
        /\ replica = [d \in Dests |-> {}]
        /\ dup = FALSE
        /\ disorder = FALSE
        /\ ops = 0

\* fan_out: the session declares or retracts r and puts the delta on each destination the
\* predicate admits, but the ones in refused, which refuse it.
Change(r, refused) ==
    LET s2 == Toggle(state, r)
        msg == IF r \in state THEN [kind |-> "retract", rows |-> {r}]
               ELSE [kind |-> "declare", rows |-> {r}]
        to == {d \in Dests : Admits(r, d)}
        out == IF Exclusion THEN refused ELSE {}
    IN /\ ops < MaxOps
       /\ Valid(s2)
       /\ refused \subseteq to
       /\ state' = s2
       /\ chan' = [d \in Dests |-> IF d \in out THEN <<>>
                                   ELSE IF d \in to \ refused THEN Append(chan[d], msg)
                                   ELSE chan[d]]
       /\ up' = [d \in Dests |-> up[d] /\ d \notin out]
       /\ synced' = [d \in Dests |-> synced[d] /\ d \notin out]
       /\ replica' = [d \in Dests |-> IF d \in out THEN {} ELSE replica[d]]
       /\ ops' = ops + 1
       /\ UNCHANGED <<dup, disorder>>

Up(d) == /\ ops < MaxOps
         /\ ~up[d]
         /\ up' = [up EXCEPT ![d] = TRUE]
         /\ ops' = ops + 1
         /\ UNCHANGED <<state, synced, chan, replica, dup, disorder>>

\* transfer: the whole admitted state, in two messages, the key expressions' first.
Transfer(d) ==
    LET keys == [kind |-> "declare", rows |-> Target(state, d) \cap Keys]
        ents == [kind |-> "declare", rows |-> Target(state, d) \cap Ents]
    IN /\ up[d] /\ ~synced[d]
       /\ chan' = [chan EXCEPT ![d] = IF KeysFirst THEN @ \o <<keys, ents>>
                                      ELSE @ \o <<ents, keys>>]
       /\ synced' = [synced EXCEPT ![d] = TRUE]
       /\ UNCHANGED <<state, up, replica, dup, disorder, ops>>

\* The link of d ends: lost, or a transfer it refused.
Down(d) == /\ ops < MaxOps
           /\ up[d]
           /\ up' = [up EXCEPT ![d] = FALSE]
           /\ synced' = [synced EXCEPT ![d] = FALSE]
           /\ chan' = [chan EXCEPT ![d] = <<>>]
           /\ replica' = [replica EXCEPT ![d] = {}]
           /\ ops' = ops + 1
           /\ UNCHANGED <<state, dup, disorder>>

\* The peer behind d reads the first message on its link.
Read(d) ==
    LET m == Head(chan[d])
    IN /\ chan[d] # <<>>
       /\ chan' = [chan EXCEPT ![d] = Tail(@)]
       /\ IF m.kind = "declare"
          THEN /\ replica' = [replica EXCEPT ![d] = @ \cup m.rows]
               /\ dup' = (dup \/ m.rows \cap replica[d] # {})
               /\ disorder' = (disorder \/ \E e \in m.rows \cap Ents : Names[e] \notin replica[d])
          ELSE /\ replica' = [replica EXCEPT ![d] = @ \ m.rows]
               /\ UNCHANGED <<dup, disorder>>
       /\ UNCHANGED <<state, up, synced, ops>>

Next == \/ \E r \in Rows, refused \in SUBSET Dests : Change(r, refused)
        \/ \E d \in Dests : Up(d) \/ Transfer(d) \/ Down(d) \/ Read(d)

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
\* No peer is told a row it holds.
AtMostOnce == ~dup

\* No peer is told an entity before the key expression it names.
InOrder == ~disorder

\* A synced destination whose link is read to its end holds exactly the state it admits.
Exact == \A d \in Dests : (up[d] /\ synced[d] /\ chan[d] = <<>>) => replica[d] = Target(state, d)

-----------------------------------------------------------------------------
\* What the peer behind d will hold once it has read its link.
RECURSIVE Apply(_, _)
Apply(rs, s) == IF s = <<>> THEN rs
                ELSE Apply(IF Head(s).kind = "declare" THEN rs \cup Head(s).rows
                           ELSE rs \ Head(s).rows, Tail(s))

Service == INSTANCE DeclarationReplicaService WITH
    Dests <- Dests, Keys <- Keys, Ents <- Ents, Narrow <- Narrow, Narrowed <- Narrowed,
    Exclusion <- Exclusion,
    state <- state,
    held <- [d \in Dests |-> Apply(replica[d], chan[d])],
    live <- up,
    told <- synced

Refines == Service!Spec

=============================================================================
