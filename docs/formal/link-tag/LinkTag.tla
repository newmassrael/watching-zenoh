------------------------------ MODULE LinkTag ------------------------------
\* How the two ends of a datagram link tell a message of their session from one of another session
\* of the same two addresses, which the network kept back or carries twice (level 2 of SCE ADR 0115,
\* D2; crates/wz-session-core/src/link_tag.rs, the policy datagram-close-tag).
\*
\* A node dials from one address, one try after another; a listener makes a link of each InitSyn, and
\* one half open is over as another try's InitSyn comes from its address, as is one that is up once
\* another was opened there (crates/wz-runtime-coop/src/udp_link.rs, PortRows). The network keeps
\* every message it was handed and may bring it at any time, any number of times, or never.
\*
\* The protocol is SCTP's Verification Tag (RFC 9260, sections 3.3.2, 8.5 and 8.5.1) with one tag for
\* both ways: the dialler draws a new one for each try, and the four messages of the handshake and
\* each Close carry it between two ends that know it. An end takes a message that carries a tag only
\* where it is its link's, and one that carries none only until it knows that its peer carries them:
\* the dialler by the InitAck, the listener by the OpenSyn. A listener that opens a link for an OpenSyn
\* whatever cookie it echoes learns nothing by one, so it answers no tag, and both ends then read each
\* message as ends that know none.
\*
\* What it keeps:
\*   SessionKept    where both ends know the tag and the listener answers it, no Close of one session ends another that is under
\*                  way, but for one the dialler asked of a try before it heard an InitAck, which may
\*                  let a later half-open link go: that dialler dials again;
\*   ConfirmedKept  an end that knows its peer to carry the tag is ended by no Close of another session,
\*                  whatever other tries of the address knew;
\*   OwnHeard       no end passes over the Close of its own session, but for a half-open link, which its
\*                  handshake's deadline ends: so between any two ends, one or both of which do not know
\*                  the tag.
\* Each constant that is a part of the protocol can be switched off, and TLC must then find a
\* violation.
\*
\* Taken as given:
\*   A tag names one try: each draws 32 bits anew, and a repetition is one in 2^32. A try is its
\*     number here, and its tag that number.
\*   A listener makes one link of an InitSyn. One it is brought again after that link is gone makes a
\*     half-open one that no dialler answers, which its deadline ends.
\*   An end that hears nothing is ended by its deadline or its lease, which are not modelled: what is
\*     lost here is a session ended early, or one whose end is heard only then.
EXTENDS Naturals, FiniteSets

CONSTANTS
    Tries,          \* how many times the node dials, bounding the exploration
    Tagging,        \* the tries whose dialler knows the tag
    Listens,        \* whether the listener knows it
    CookieFresh,    \* the listener opens a link only for the OpenSyn that echoes that link's cookie
    Tags,           \* a node that knows the tag carries it and judges by it
    Refuses,        \* a message with no tag is refused of a peer known to carry it
    LearnsFirst,    \* and of no other
    JudgesAnswer,   \* the dialler judges the listener's two answers as it judges a Close
    OpenCarries,    \* the listener learns by the OpenSyn, and not by the InitSyn, that its peer does
    BindsFirst      \* the listener answers a tag only where CookieFresh ties the OpenSyn to its link

NoTag == 0
Sessions == 1..Tries
Standing == {"half", "up"}
Dialling == {"init", "open", "up"}

ASSUME Tagging \subseteq Sessions

VARIABLES
    net,     \* every message sent, each as often as the network likes
    cur,     \* the try under way, 0 before the first; the tries before it are gone
    dial,    \* where it stands: none, init, open, up or over
    dKnows,  \* it knows that its peer carries the tag
    dRow,    \* the listener's link it is linked to, by the InitSyn that made it; 0 before an answer
    row,     \* the listener's links, by the try whose InitSyn made each: none, half, up or over
    rTag,    \* the tag each holds
    rKnows,  \* it knows that its peer carries the tag
    rPeer,   \* the try each is linked to
    lost,    \* the ends of a session under way that another session's Close ended
    deaf     \* where the ends stood that passed over their own session's Close

vars == <<net, cur, dial, dKnows, dRow, row, rTag, rKnows, rPeer, lost, deaf>>

DiallerKnows == Tags /\ cur \in Tagging
ListenerKnows == Tags /\ Listens /\ (BindsFirst => CookieFresh)

\* The one judgement of a message that carries the tag got (NoTag for none), by an end that knows
\* tags or not, whose link holds the tag held, its peer known to carry it or not.
Takes(knows, held, peerKnows, got) ==
    \/ ~knows
    \/ IF got # NoTag
       THEN got = held
       ELSE IF LearnsFirst THEN ~(Refuses /\ peerKnows) ELSE held = NoTag

Message(kind, of, tag, cookie) == [kind |-> kind, of |-> of, tag |-> tag, cookie |-> cookie]

Init == /\ net = {}
        /\ cur = 0
        /\ dial = "none"
        /\ dKnows = FALSE
        /\ dRow = 0
        /\ row = [r \in Sessions |-> "none"]
        /\ rTag = [r \in Sessions |-> NoTag]
        /\ rKnows = [r \in Sessions |-> FALSE]
        /\ rPeer = [r \in Sessions |-> 0]
        /\ lost = {}
        /\ deaf = {}

-----------------------------------------------------------------------------
\* The dialler.

\* The next try begins, the one before closed, or gone with its process and no word.
Dial == /\ cur < Tries
        /\ cur' = cur + 1
        /\ dial' = "init"
        /\ dKnows' = FALSE
        /\ dRow' = 0
        /\ net' = net \cup {Message("InitSyn", cur + 1,
                                    IF Tags /\ cur + 1 \in Tagging THEN cur + 1 ELSE NoTag, 0)}
        /\ UNCHANGED <<row, rTag, rKnows, rPeer, lost, deaf>>

HearInitAck(m) ==
    /\ dial = "init"
    /\ m.kind = "InitAck"
    /\ ~JudgesAnswer \/ Takes(DiallerKnows, cur, dKnows, m.tag)
    /\ dial' = "open"
    /\ dKnows' = (DiallerKnows /\ m.tag = cur)
    /\ dRow' = m.of
    /\ net' = net \cup {Message("OpenSyn", cur, IF dKnows' THEN cur ELSE NoTag, m.of)}
    /\ UNCHANGED <<cur, row, rTag, rKnows, rPeer, lost, deaf>>

HearOpenAck(m) ==
    /\ dial = "open"
    /\ m.kind = "OpenAck"
    /\ ~JudgesAnswer \/ Takes(DiallerKnows, cur, dKnows, m.tag)
    /\ dial' = "up"
    /\ dRow' = m.of
    /\ UNCHANGED <<net, cur, dKnows, row, rTag, rKnows, rPeer, lost, deaf>>

DiallerCloses ==
    /\ dial \in Dialling
    /\ dial' = "over"
    /\ net' = net \cup {Message("CloseOfDialler", cur, IF dKnows THEN cur ELSE NoTag, 0)}
    /\ UNCHANGED <<cur, dKnows, dRow, row, rTag, rKnows, rPeer, lost, deaf>>

DiallerHearsClose(m) ==
    /\ dial \in Dialling
    /\ m.kind = "CloseOfListener"
    /\ LET own == m.of = dRow \/ (dial = "init" /\ m.of = cur)
       IN IF Takes(DiallerKnows, cur, dKnows, m.tag)
          THEN /\ dial' = "over"
               /\ lost' = IF own THEN lost ELSE lost \cup {[at |-> dial, knew |-> dKnows]}
               /\ UNCHANGED deaf
          ELSE /\ deaf' = IF own THEN deaf \cup {dial} ELSE deaf
               /\ UNCHANGED <<dial, lost>>
    /\ UNCHANGED <<net, cur, dKnows, dRow, row, rTag, rKnows, rPeer>>

-----------------------------------------------------------------------------
\* The listener.

HearInitSyn(m) ==
    /\ m.kind = "InitSyn"
    /\ row[m.of] = "none"
    /\ row' = [r \in Sessions |-> IF r = m.of THEN "half"
                                  ELSE IF row[r] = "half" THEN "over" ELSE row[r]]
    /\ rTag' = [rTag EXCEPT ![m.of] = IF ListenerKnows THEN m.tag ELSE NoTag]
    /\ rPeer' = [rPeer EXCEPT ![m.of] = m.of]
    /\ net' = net \cup {Message("InitAck", m.of, rTag'[m.of], 0)}
    /\ UNCHANGED <<cur, dial, dKnows, dRow, rKnows, lost, deaf>>

HearOpenSyn(m, r) ==
    /\ m.kind = "OpenSyn"
    /\ row[r] = "half"
    /\ CookieFresh => m.cookie = r
    /\ Takes(ListenerKnows, rTag[r], FALSE, m.tag)
    /\ row' = [s \in Sessions |-> IF s = r THEN "up"
                                  ELSE IF row[s] = "up" THEN "over" ELSE row[s]]
    /\ rKnows' = [rKnows EXCEPT ![r] = rTag[r] # NoTag /\ (OpenCarries => m.tag = rTag[r])]
    /\ rTag' = [rTag EXCEPT ![r] = IF rKnows'[r] THEN @ ELSE NoTag]
    /\ rPeer' = [rPeer EXCEPT ![r] = m.of]
    /\ net' = net \cup {Message("OpenAck", r, rTag'[r], 0)}
    /\ UNCHANGED <<cur, dial, dKnows, dRow, lost, deaf>>

\* A half-open link beside one that is up says nothing as it ends (PortRows::goes).
ListenerCloses(r) ==
    /\ row[r] \in Standing
    /\ row' = [row EXCEPT ![r] = "over"]
    /\ net' = IF row[r] = "half" /\ \E s \in Sessions : row[s] = "up"
              THEN net
              ELSE net \cup {Message("CloseOfListener", r, rTag[r], 0)}
    /\ UNCHANGED <<cur, dial, dKnows, dRow, rTag, rKnows, rPeer, lost, deaf>>

\* The links a Close is handed to: that of its tag, and else the one that stands longest at the
\* address, which is the one that is up (PortRows::route).
Handed(m) ==
    LET tagged == {r \in Sessions : row[r] \in Standing /\ m.tag # NoTag /\ rTag[r] = m.tag}
        up == {r \in Sessions : row[r] = "up"}
    IN IF tagged # {} THEN tagged
       ELSE IF up # {} THEN up ELSE {r \in Sessions : row[r] = "half"}

ListenerHearsClose(m) ==
    /\ m.kind = "CloseOfDialler"
    /\ LET taken == {r \in Handed(m) : Takes(ListenerKnows, rTag[r], rKnows[r], m.tag)}
           own == {r \in Sessions : row[r] \in Standing /\ rPeer[r] = m.of}
           hurt == {r \in taken \ own : rPeer[r] = cur /\ dial \in Dialling}
       IN /\ row' = [r \in Sessions |-> IF r \in taken THEN "over" ELSE row[r]]
          /\ lost' = lost \cup {[at |-> row[r], knew |-> rKnows[r]] : r \in hurt}
          /\ deaf' = deaf \cup {row[r] : r \in own \ taken}
    /\ UNCHANGED <<net, cur, dial, dKnows, dRow, rTag, rKnows, rPeer>>

-----------------------------------------------------------------------------
Next == \/ Dial
        \/ DiallerCloses
        \/ \E r \in Sessions : ListenerCloses(r)
        \/ \E m \in net :
              \/ HearInitAck(m)
              \/ HearOpenAck(m)
              \/ DiallerHearsClose(m)
              \/ HearInitSyn(m)
              \/ \E r \in Sessions : HearOpenSyn(m, r)
              \/ ListenerHearsClose(m)

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
SessionKept == \A end \in lost : end.at = "half"

ConfirmedKept == \A end \in lost : ~end.knew

OwnHeard == deaf \subseteq {"half"}

\* What does not hold: the Close of a try that heard no answer yet carries no tag.
NothingLost == lost = {}

=============================================================================
