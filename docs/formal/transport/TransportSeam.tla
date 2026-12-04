---- MODULE TransportSeam ----
\* The contract module of the seam `transport_seam` (docs/adr/0170, D4), written by
\* `sce-codegen contract-module sources/session/proposed/transport_seam.scxml`, never by hand. Its
\* states are the abstract states and world states the contract reaches,
\* each operation an action of its precondition that chooses its result and
\* the fields its postcondition names and leaves every other field unchanged.
EXTENDS Integers, Sequences

CONSTANTS ByteValues, MaxBytesLength, IntValues

VARIABLES state, world

vars == <<state, world>>

\* The byte strings of at most n bytes and of at most MaxBytesLength,
\* each byte of ByteValues.
BytesUpTo(n) ==
    UNION {[1..k -> ByteValues] : k \in 0..(IF n < MaxBytesLength THEN n ELSE MaxBytesLength)}

TxResultValues == {"sent", "dropped"}

Uint8Values == {v \in IntValues : 0 =< v /\ v =< 255}

Bytes64 == BytesUpTo(64)

Bytes2048 == BytesUpTo(2048)

\* The seam `link_tx` below, at `link`: its states, and the states its init leaves.
LinkWorlds == [sent : Bytes64]
LinkStates == [open : BOOLEAN, world : LinkWorlds]
LinkStart(Below) ==
    /\ Below.open = TRUE
    /\ \E WorldBefore \in LinkWorlds :
           /\ WorldBefore.sent = <<>>
           /\ Below.world = WorldBefore

\* The world states: this seam's, and the state of each seam below.
Worlds == [encoded : Bytes2048, encoded_mid : Uint8Values, encoded_ack : BOOLEAN, encoded_reason : Uint8Values, link : LinkStates]

StateInitial == [open |-> FALSE]

\* The declared initial values, and the init's contract on its success.
Init ==
    /\ state = StateInitial
    /\ \E WorldBefore \in Worlds :
           /\ WorldBefore.encoded = <<>>
           /\ WorldBefore.encoded_mid = 0
           /\ WorldBefore.encoded_ack = FALSE
           /\ WorldBefore.encoded_reason = 0
           /\ LinkStart(WorldBefore.link)
           /\ world = WorldBefore

\* The operation `send_init_syn`.
SendInitSyn ==
    /\ state.open /\ world.link.open
    /\ \E result \in TxResultValues :
           /\ UNCHANGED state
           /\ world' \in [encoded : Bytes2048, encoded_mid : Uint8Values, encoded_ack : BOOLEAN, encoded_reason : {world.encoded_reason}, link : [open : {world.link.open}, world : [sent : Bytes64]]]
           /\ IF (result = "sent") THEN (((world'.link.world.sent = world'.encoded) /\ (world'.encoded_mid = 1)) /\ (~world'.encoded_ack)) ELSE (world'.link.world.sent = world.link.world.sent)

\* The operation `send_open_syn`.
SendOpenSyn ==
    /\ state.open /\ world.link.open
    /\ \E result \in TxResultValues :
           /\ UNCHANGED state
           /\ world' \in [encoded : Bytes2048, encoded_mid : Uint8Values, encoded_ack : BOOLEAN, encoded_reason : {world.encoded_reason}, link : [open : {world.link.open}, world : [sent : Bytes64]]]
           /\ IF (result = "sent") THEN (((world'.link.world.sent = world'.encoded) /\ (world'.encoded_mid = 2)) /\ (~world'.encoded_ack)) ELSE (world'.link.world.sent = world.link.world.sent)

\* The operation `send_init_ack_with_cookie`.
SendInitAckWithCookie ==
    /\ state.open /\ world.link.open
    /\ \E result \in TxResultValues :
           /\ UNCHANGED state
           /\ world' \in [encoded : Bytes2048, encoded_mid : Uint8Values, encoded_ack : BOOLEAN, encoded_reason : {world.encoded_reason}, link : [open : {world.link.open}, world : [sent : Bytes64]]]
           /\ IF (result = "sent") THEN (((world'.link.world.sent = world'.encoded) /\ (world'.encoded_mid = 1)) /\ world'.encoded_ack) ELSE (world'.link.world.sent = world.link.world.sent)

\* The operation `send_open_ack`.
SendOpenAck ==
    /\ state.open /\ world.link.open
    /\ \E result \in TxResultValues :
           /\ UNCHANGED state
           /\ world' \in [encoded : Bytes2048, encoded_mid : Uint8Values, encoded_ack : BOOLEAN, encoded_reason : {world.encoded_reason}, link : [open : {world.link.open}, world : [sent : Bytes64]]]
           /\ IF (result = "sent") THEN (((world'.link.world.sent = world'.encoded) /\ (world'.encoded_mid = 2)) /\ world'.encoded_ack) ELSE (world'.link.world.sent = world.link.world.sent)

\* The operation `send_keep_alive`.
SendKeepAlive ==
    /\ state.open /\ world.link.open
    /\ \E result \in TxResultValues :
           /\ UNCHANGED state
           /\ world' \in [encoded : Bytes2048, encoded_mid : Uint8Values, encoded_ack : BOOLEAN, encoded_reason : {world.encoded_reason}, link : [open : {world.link.open}, world : [sent : Bytes64]]]
           /\ IF (result = "sent") THEN (((world'.link.world.sent = world'.encoded) /\ (world'.encoded_mid = 4)) /\ (~world'.encoded_ack)) ELSE (world'.link.world.sent = world.link.world.sent)

\* The operation `send_close_frame_with_reason`.
SendCloseFrameWithReason ==
    \E reason \in Uint8Values :
        /\ state.open /\ world.link.open
        /\ reason =< 7
        /\ \E result \in TxResultValues :
               /\ UNCHANGED state
               /\ world' \in [encoded : Bytes2048, encoded_mid : Uint8Values, encoded_ack : BOOLEAN, encoded_reason : Uint8Values, link : [open : {world.link.open}, world : [sent : Bytes64]]]
               /\ IF (result = "sent") THEN ((((world'.link.world.sent = world'.encoded) /\ (world'.encoded_mid = 3)) /\ (~world'.encoded_ack)) /\ (world'.encoded_reason = reason)) ELSE (world'.link.world.sent = world.link.world.sent)

\* The operation `send_join`.
SendJoin ==
    /\ state.open /\ world.link.open
    /\ \E result \in TxResultValues :
           /\ UNCHANGED state
           /\ world' \in [encoded : Bytes2048, encoded_mid : Uint8Values, encoded_ack : BOOLEAN, encoded_reason : {world.encoded_reason}, link : [open : {world.link.open}, world : [sent : Bytes64]]]
           /\ IF (result = "sent") THEN (((world'.link.world.sent = world'.encoded) /\ (world'.encoded_mid = 7)) /\ (~world'.encoded_ack)) ELSE (world'.link.world.sent = world.link.world.sent)

\* The operation `dial_endpoint`.
DialEndpoint ==
    /\ state' \in [open : BOOLEAN]
    /\ UNCHANGED world
    /\ state'.open

\* The operation `take_link`.
TakeLink ==
    /\ state' \in [open : BOOLEAN]
    /\ UNCHANGED world
    /\ state'.open

\* The operation `give_up_dial`.
GiveUpDial ==
    /\ state' \in [open : BOOLEAN]
    /\ UNCHANGED world
    /\ ~state'.open

\* The operation `release_link`.
ReleaseLink ==
    /\ state' \in [open : BOOLEAN]
    /\ UNCHANGED world
    /\ ~state'.open

\* The operation `let_go`.
LetGo ==
    /\ state' \in [open : BOOLEAN]
    /\ UNCHANGED world
    /\ ~state'.open

\* The operation `lose_link`.
LoseLink ==
    /\ state' \in [open : BOOLEAN]
    /\ UNCHANGED world
    /\ ~state'.open

\* The operation `open_multicast_link`.
OpenMulticastLink ==
    /\ state' \in [open : BOOLEAN]
    /\ UNCHANGED world
    /\ state'.open

\* The operation `release_multicast_link`.
ReleaseMulticastLink ==
    /\ state' \in [open : BOOLEAN]
    /\ UNCHANGED world
    /\ ~state'.open

\* The operation `end_session`.
EndSession ==
    /\ state' \in [open : BOOLEAN]
    /\ UNCHANGED world
    /\ ~state'.open

Next ==
    \/ SendInitSyn
    \/ SendOpenSyn
    \/ SendInitAckWithCookie
    \/ SendOpenAck
    \/ SendKeepAlive
    \/ SendCloseFrameWithReason
    \/ SendJoin
    \/ DialEndpoint
    \/ TakeLink
    \/ GiveUpDial
    \/ ReleaseLink
    \/ LetGo
    \/ LoseLink
    \/ OpenMulticastLink
    \/ ReleaseMulticastLink
    \/ EndSession

Spec == Init /\ [][Next]_vars
====