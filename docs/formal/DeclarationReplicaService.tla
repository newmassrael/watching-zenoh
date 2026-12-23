---------------------- MODULE DeclarationReplicaService ----------------------
(***************************************************************************)
(* What a peer reached through a destination of a session (a unicast face  *)
(* or a multicast group) may rely on of the declarations it holds of that  *)
(* session (level 1 of SCE ADR 0115, D1). No channel, cursor, mark or      *)
(* send is in it (docs/design/declarations-sent-once.md, section 3.1).       *)
(*                                                                         *)
(* The session's declarations are one state: key expressions, and the     *)
(* entities that name them. A destination admits some rows (its link      *)
(* set). While a destination is live, its peer is told the state once      *)
(* (TOLD), and from then on every change of an admitted row.               *)
(*                                                                         *)
(* A destination may refuse a change. With Exclusion (the switch of        *)
(* section 4 of the design, on in wz's host profiles) a refusal ends       *)
(* the destination, whose peer then holds nothing, until it comes back and *)
(* is told the state again; so a told peer holds exactly the admitted      *)
(* state (Exact) and never an entity without its key (Named). Without it   *)
(* (the zenoh-pico preset, as zenoh-pico's peer ignores a refused send:    *)
(* `vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_flush_buffer(`, *)
(* which drops each peer's send result)                                    *)
(* the refusing peer misses the change and holds what it held.             *)
(*                                                                         *)
(* Taken as given:                                                         *)
(*   Nothing: it is what a peer may rely on, and names no mechanism.       *)
(***************************************************************************)
CONSTANTS Dests,      \* the destinations a session reaches peers through
          Keys,       \* the key expression rows
          Ents,       \* the entity rows
          Narrow,     \* an entity whose link set is one destination
          Narrowed,   \* that destination
          Exclusion   \* a refused change ends the refusing destination

Rows == Keys \cup Ents

\* Names[e]: the key expression the entity e names; every entity names the one key of the
\* exploration.
Names == [e \in Ents |-> CHOOSE k \in Keys : TRUE]

\* Admit[r]: the destinations the row r goes to (its link set).
Admit == [r \in Rows |-> IF r = Narrow THEN {Narrowed} ELSE Dests]

VARIABLES state,  \* the rows the session declares
          held,   \* held[d]: the rows the peer behind d holds of this session
          live,   \* live[d]: d is up
          told    \* told[d]: the peer behind d has been told the state since d came up

vars == <<state, held, live, told>>

Valid(s) == \A e \in s \cap Ents : Names[e] \in s

Target(s, d) == {r \in s : d \in Admit[r]}

Init == /\ state = {}
        /\ held = [d \in Dests |-> {}]
        /\ live = [d \in Dests |-> FALSE]
        /\ told = [d \in Dests |-> FALSE]

Toggle(s, r) == IF r \in s THEN s \ {r} ELSE s \cup {r}

\* The session declares r, or retracts it, and every told destination that admits r is told,
\* but the ones in miss, which refused it.
Change(r, miss) ==
    LET s2 == Toggle(state, r)
        reached == {d \in Dests : live[d] /\ told[d] /\ d \in Admit[r]}
    IN /\ Valid(s2)
       /\ miss \subseteq reached
       /\ state' = s2
       /\ IF Exclusion
          THEN /\ live' = [d \in Dests |-> live[d] /\ d \notin miss]
               /\ told' = [d \in Dests |-> told[d] /\ d \notin miss]
               /\ held' = [d \in Dests |-> IF d \in miss THEN {}
                                           ELSE IF d \in reached THEN Toggle(held[d], r)
                                           ELSE held[d]]
          ELSE /\ UNCHANGED <<live, told>>
               /\ held' = [d \in Dests |-> IF d \in reached \ miss THEN Toggle(held[d], r)
                                           ELSE held[d]]

Up(d) == /\ ~live[d]
         /\ live' = [live EXCEPT ![d] = TRUE]
         /\ UNCHANGED <<state, held, told>>

Sync(d) == /\ live[d] /\ ~told[d]
           /\ held' = [held EXCEPT ![d] = Target(state, d)]
           /\ told' = [told EXCEPT ![d] = TRUE]
           /\ UNCHANGED <<state, live>>

Down(d) == /\ live[d]
           /\ live' = [live EXCEPT ![d] = FALSE]
           /\ told' = [told EXCEPT ![d] = FALSE]
           /\ held' = [held EXCEPT ![d] = {}]
           /\ UNCHANGED state

Next == \/ \E r \in Rows, miss \in SUBSET Dests : Change(r, miss)
        \/ \E d \in Dests : Up(d) \/ Sync(d) \/ Down(d)

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
\* A told peer holds exactly the state its destination admits (with Exclusion).
Exact == \A d \in Dests : (live[d] /\ told[d]) => held[d] = Target(state, d)

\* A peer never holds an entity without the key expression it names (with Exclusion).
Named == \A d \in Dests : \A e \in held[d] \cap Ents : Names[e] \in held[d]

=============================================================================
