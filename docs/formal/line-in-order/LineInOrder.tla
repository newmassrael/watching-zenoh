---------------------------- MODULE LineInOrder ----------------------------
\* How a session hands its program what a link brings while it owes the link answers: from the first
\* query that waits on, everything is kept in the link's line, one bounded store in the order sent,
\* and where the store has no room for what comes next, the oldest record of the line that is no query
\* goes past the queries before it (crates/wz-capi-coop/src/engine/direct.rs, Session::line_next,
\* DirectSink::hand_kept, leaves_request and keep_in_line; crates/wz-capi-coop/src/engine/parked.rs;
\* docs/design/reader-stops-for-room.md, section 5).
\*
\* Two sessions, one stream each way, bounded. Each asked the other its queries and then sent its
\* puts before either read; a put more is sent at any time. A query handed to its program makes
\* answers, which the session sends as the stream has room for them, and no query is handed while
\* one is owed.
\*
\* Why the order alone does not do: a query handed makes messages the other way, so two sessions that
\* each wait for the other to read stand still for good where the order may never be left (the
\* message-dependent deadlock of request and reply over one bounded channel; Song and Pinkston, IEEE
\* TPDS 14(3), 2003). The way past the queries is the escape of Duato's condition (IEEE TPDS 4(12),
\* 1993): what takes it waits for nothing, so it always empties.
\*
\* What it keeps:
\*   InOrder        what is no query is handed in the order sent, and the queries are, each among its
\*                  own kind;
\*   PassedForRoom  a record is handed before a query sent before it only where the store has no room
\*                  for what the link brings next;
\*   Ends           under fairness, everything sent is handed and every answer sent.
\* Each constant that is a part of the protocol can be switched off, and TLC must then find a
\* violation.
\*
\* Taken as given:
\*   The read of a link, the hand of its line and the room of its stream are one thread's at a time,
\*     as its row's read slot has it.
\*   Queries alone never fill both the store and the stream each way: nothing of a line of queries can
\*     go before its turn, so two sessions that ask past both and answer each other stand still.
EXTENDS Naturals, Sequences

CONSTANTS
    Asks,           \* the queries each session asked before either read
    Puts,           \* the puts each sent behind them
    Later,          \* the puts each sends at any time
    Answers,        \* the messages that answer one query
    Stream,         \* what a stream holds
    Store,          \* what a session's store holds
    AskWeight,      \* what a query takes of either
    PutWeight,      \* what a put does
    AnswerWeight,   \* what an answer does
    KeepsRecords,   \* what comes behind a query that waits is kept, whatever it is
    Escapes,        \* with no room for what comes next, a record goes past the queries before it
    OldestFirst,    \* the record that goes past is the oldest of the line
    LineFirst       \* what the line holds goes before what the link's stream does

Sides == {"here", "there"}
Other(s) == IF s = "here" THEN "there" ELSE "here"

VARIABLES
    stream,   \* what is on its way to each session, in the order sent
    line,     \* what each keeps of it, in the order sent
    owed,     \* the answers each owes
    sent,     \* the messages each sent: the number of the last
    later,    \* the puts each sends yet
    asked,    \* the greatest number of a query each handed to its program
    heard,    \* the greatest number of what is no query each handed
    swapped,  \* whether two messages of one kind were handed out of their order
    early     \* whether a record went before a query with room in the store

vars == <<stream, line, owed, sent, later, asked, heard, swapped, early>>

Message(k, n) == [kind |-> k, number |-> n]

Weight(m) == CASE m.kind = "ask" -> AskWeight
               [] m.kind = "put" -> PutWeight
               [] OTHER -> AnswerWeight

RECURSIVE Weighed(_)
Weighed(ms) == IF ms = <<>> THEN 0 ELSE Weight(Head(ms)) + Weighed(Tail(ms))

Init ==
    /\ stream = [s \in Sides |-> [n \in 1..(Asks + Puts) |->
                                    Message(IF n <= Asks THEN "ask" ELSE "put", n)]]
    /\ line = [s \in Sides |-> <<>>]
    /\ owed = [s \in Sides |-> 0]
    /\ sent = [s \in Sides |-> Asks + Puts]
    /\ later = [s \in Sides |-> Later]
    /\ asked = [s \in Sides |-> 0]
    /\ heard = [s \in Sides |-> 0]
    /\ swapped = FALSE
    /\ early = FALSE

-----------------------------------------------------------------------------
\* s sends its peer a message of kind k, which the stream has room for.
Send(s, k) ==
    /\ Weighed(stream[Other(s)]) + Weight(Message(k, 0)) <= Stream
    /\ stream' = [stream EXCEPT ![Other(s)] = Append(@, Message(k, sent[s] + 1))]
    /\ sent' = [sent EXCEPT ![s] = @ + 1]

Answer(s) ==
    /\ owed[s] > 0
    /\ Send(s, "answer")
    /\ owed' = [owed EXCEPT ![s] = @ - 1]
    /\ UNCHANGED <<line, later, asked, heard, swapped, early>>

PutLater(s) ==
    /\ later[s] > 0
    /\ Send(s, "put")
    /\ later' = [later EXCEPT ![s] = @ - 1]
    /\ UNCHANGED <<line, owed, asked, heard, swapped, early>>

-----------------------------------------------------------------------------
\* s hands its program m, the store with room for what the link brings next or not.
Hand(s, m, room) ==
    /\ IF m.kind = "ask"
         THEN /\ owed' = [owed EXCEPT ![s] = Answers]
              /\ asked' = [asked EXCEPT ![s] = IF m.number > @ THEN m.number ELSE @]
              /\ swapped' = (swapped \/ m.number < asked[s])
              /\ UNCHANGED <<heard, early>>
         ELSE /\ heard' = [heard EXCEPT ![s] = IF m.number > @ THEN m.number ELSE @]
              /\ swapped' = (swapped \/ m.number < heard[s])
              /\ early' = (early \/ (room /\ \E i \in DOMAIN line[s] :
                                        line[s][i].kind = "ask" /\ line[s][i].number < m.number))
              /\ UNCHANGED <<owed, asked>>
    /\ UNCHANGED <<sent, later>>

Next1(s) == Head(stream[s])
TakeNext(s) == stream' = [stream EXCEPT ![s] = Tail(@)]

\* Nothing owed: the first of the line goes, and what the link holds where the line holds nothing.
HandLine(s) ==
    /\ owed[s] = 0
    /\ line[s] # <<>>
    /\ Hand(s, Head(line[s]), FALSE)
    /\ line' = [line EXCEPT ![s] = Tail(@)]
    /\ UNCHANGED stream

Read(s) ==
    /\ owed[s] = 0
    /\ stream[s] # <<>>
    /\ line[s] = <<>> \/ ~LineFirst
    /\ Hand(s, Next1(s), FALSE)
    /\ TakeNext(s)
    /\ UNCHANGED line

\* Answers owed: what is no query is handed where nothing waits before it.
ReadBeforeAny(s) ==
    /\ owed[s] > 0
    /\ stream[s] # <<>>
    /\ line[s] = <<>>
    /\ Next1(s).kind # "ask"
    /\ Hand(s, Next1(s), FALSE)
    /\ TakeNext(s)
    /\ UNCHANGED line

\* Whether what comes next stands behind the line of s.
Behind(s) ==
    /\ owed[s] > 0
    /\ stream[s] # <<>>
    /\ line[s] # <<>> \/ Next1(s).kind = "ask"

Fits(s) == Weighed(line[s]) + Weight(Next1(s)) <= Store

Keep(s) ==
    /\ Behind(s)
    /\ KeepsRecords \/ Next1(s).kind = "ask"
    /\ Fits(s)
    /\ line' = [line EXCEPT ![s] = Append(@, Next1(s))]
    /\ TakeNext(s)
    /\ UNCHANGED <<owed, sent, later, asked, heard, swapped, early>>

\* Without the part: what is no query is handed as it is read, the queries before it kept.
ReadPast(s) ==
    /\ Behind(s)
    /\ ~KeepsRecords
    /\ Next1(s).kind # "ask"
    /\ Hand(s, Next1(s), Fits(s))
    /\ TakeNext(s)
    /\ UNCHANGED line

Records(s) == {i \in DOMAIN line[s] : line[s][i].kind # "ask"}
Oldest(s) == CHOOSE i \in Records(s) : \A j \in Records(s) : i <= j

\* No room for what comes next: the oldest record of the line goes past the queries before it, and
\* what comes next itself where the line holds none.
Pass(s) ==
    /\ Behind(s)
    /\ KeepsRecords \/ Next1(s).kind = "ask"
    /\ Escapes
    /\ ~Fits(s)
    /\ IF OldestFirst /\ Records(s) # {}
         THEN LET i == Oldest(s) IN
              /\ Hand(s, line[s][i], FALSE)
              /\ line' = [line EXCEPT ![s] = SubSeq(@, 1, i - 1) \o SubSeq(@, i + 1, Len(@))]
              /\ UNCHANGED stream
         ELSE /\ Next1(s).kind # "ask"
              /\ Hand(s, Next1(s), FALSE)
              /\ TakeNext(s)
              /\ UNCHANGED line

-----------------------------------------------------------------------------
Step(s) == \/ Answer(s) \/ HandLine(s) \/ Read(s) \/ ReadBeforeAny(s)
           \/ Keep(s) \/ ReadPast(s) \/ Pass(s)

Next == \E s \in Sides : Step(s) \/ PutLater(s)

Spec == Init /\ [][Next]_vars

LiveSpec == Spec /\ \A s \in Sides : WF_vars(Step(s)) /\ WF_vars(PutLater(s))

-----------------------------------------------------------------------------
InOrder == ~swapped

PassedForRoom == ~early

Over == \A s \in Sides : stream[s] = <<>> /\ line[s] = <<>> /\ owed[s] = 0 /\ later[s] = 0

Ends == <>Over

=============================================================================
