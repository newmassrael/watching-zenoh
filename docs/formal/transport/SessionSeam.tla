---- MODULE SessionSeam ----
\* The contract module of the seam `session_seam` (docs/adr/0170, D4), written by
\* `sce-codegen contract-module sources/session/proposed/session_seam.scxml`, never by hand. Its
\* states are the abstract states and world states the contract reaches,
\* each operation an action of its precondition that chooses its result and
\* the fields its postcondition names and leaves every other field unchanged.
EXTENDS Integers, Sequences

VARIABLES state

vars == <<state>>

StateInitial == [established |-> FALSE, up |-> FALSE, running |-> FALSE, member |-> FALSE]

\* The declared initial values, and the init's contract on its success.
Init ==
    /\ state = StateInitial
    /\ TRUE

\* The operation `enable_rx_tx_regions`.
EnableRxTxRegions ==
    UNCHANGED state

\* The operation `record_established_at`.
RecordEstablishedAt ==
    /\ ~state.established
    /\ state' \in [established : BOOLEAN, up : {state.up}, running : {state.running}, member : {state.member}]
    /\ state'.established

\* The operation `bring_up`.
BringUp ==
    /\ state.established
    /\ state' \in [established : {state.established}, up : BOOLEAN, running : {state.running}, member : {state.member}]
    /\ state'.up

\* The operation `leave_established`.
LeaveEstablished ==
    /\ state' \in [established : BOOLEAN, up : BOOLEAN, running : {state.running}, member : {state.member}]
    /\ (~state'.established) /\ (~state'.up)

\* The operation `free_pool_slots`.
FreePoolSlots ==
    UNCHANGED state

\* The operation `enter_running`.
EnterRunning ==
    /\ state' \in [established : {state.established}, up : {state.up}, running : BOOLEAN, member : {state.member}]
    /\ state'.running

\* The operation `init_rx_seq`.
InitRxSeq ==
    /\ state' \in [established : {state.established}, up : {state.up}, running : {state.running}, member : BOOLEAN]
    /\ state'.member

\* The operation `emit_peer_lost`.
EmitPeerLost ==
    /\ state.member
    /\ state' \in [established : {state.established}, up : {state.up}, running : {state.running}, member : BOOLEAN]
    /\ ~state'.member

Next ==
    \/ EnableRxTxRegions
    \/ RecordEstablishedAt
    \/ BringUp
    \/ LeaveEstablished
    \/ FreePoolSlots
    \/ EnterRunning
    \/ InitRxSeq
    \/ EmitPeerLost

Spec == Init /\ [][Next]_vars
====