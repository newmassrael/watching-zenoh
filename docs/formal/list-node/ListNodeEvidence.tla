--------------------------- MODULE ListNodeEvidence ---------------------------
(***************************************************************************)
(* What a session may take as proof that a silent member of its group      *)
(* names keys by the list both hold, and not by numbers of its own.        *)
(*                                                                         *)
(* THE NODE is of one of two kinds. "own" is zenoh-pico 1.10.2 with        *)
(* multicast declarations on; "list" holds the list and declares nothing.  *)
(* What is read of "own" (vendor/zenoh-pico/src):                          *)
(*   - a declare puts the key in the table, or counts one handle more of   *)
(*     it there, and sends a KeyExpr of its number in either case before   *)
(*     the handle is given (net/primitives.c, _z_declare_resource;         *)
(*     session/resource.c, _z_register_resource_inner);                    *)
(*   - numbers go up and none is given twice (_z_get_resource_id);         *)
(*   - the last handle let go of takes the key out of the table, and the   *)
(*     Undeclare is sent after that, in a second step                      *)
(*     (net/primitives.c, _z_undeclare_resource);                          *)
(*   - a put names its key by the number of a handle it holds, so no       *)
(*     handle in a put's hand is the one let go of: z_undeclare_keyexpr    *)
(*     and z_undeclare_publisher take it moved (api/api.c). Overlap =      *)
(*     TRUE is a program that breaks this rule;                            *)
(*   - an ask for the keys is answered by a copy of the table, sent one    *)
(*     by one, and a Final of the ask's id; one for no keys by the Final   *)
(*     alone (session/interest.c).                                         *)
(*                                                                         *)
(* THE CHANNELS. The reliable one keeps its order and counts, so what is   *)
(* lost of it is seen as a hole by the next message of it, and not before. *)
(* The best effort one counts apart: nothing of it says what the other     *)
(* lost, and the two are heard in any order beside each other. A JOIN may  *)
(* show a hole, or, read without a lock, say less than was sent, which     *)
(* shows nothing (JoinTells).                                              *)
(*                                                                         *)
(* THE SESSION meets the node before it sent anything or later. It hands   *)
(* a value it holds proof for and counts every other.                      *)
(*                                                                         *)
(* The rule kept (ListNodeEvidence.cfg): nothing was missed on the         *)
(* reliable channel from the node's first message, or from an ask only     *)
(* this session's id is of through its Final, up to a reliable value named *)
(* by a number of the list that no KeyExpr was heard of. That value and    *)
(* all after it, on either channel and past any loss, are read by the      *)
(* list. A KeyExpr or an Undeclare heard ends it for the node's life.      *)
(*                                                                         *)
(* Why: a value of number n sent after the answer began is sent under a    *)
(* handle. If the key was in the table at the answer's copy, its KeyExpr   *)
(* is in the answer. If not, the handle was made after the copy, as a      *)
(* number is never given twice, and its KeyExpr went out before the value  *)
(* and after the copy. Either is heard, or its loss is seen by the value.  *)
(*                                                                         *)
(* What the state holds. What is over is not kept, so a run may be of any  *)
(* length, with any number of declares, puts and asks:                     *)
(*   - no reader looks at the number a message names, so a message is its  *)
(*     kind alone. "lost" stands for one or more lost in a row, and        *)
(*     nothing is laid behind a KeyExpr or an Undeclare ("key"), which     *)
(*     ends what the session may take for proof;                           *)
(*   - a number nothing is left of stands for the next one the node gives; *)
(*   - of the asks only whether one is the last made is told apart, as no  *)
(*     other answer's end says anything: its Final is not laid;            *)
(*   - a JOIN ends what was sent before it unheard, so that is not laid;   *)
(*   - with a "key" heard the run is over, in one state for all.           *)
(* Each step of a node and a session that kept all of it is one step here, *)
(* or none.                                                                *)
(*                                                                         *)
(* Taken as given: the Interest's id is the session's own (32 bits: a mark *)
(* bit, 20 of a hash of the session's id and 11 counted; UniqueAsk = FALSE *)
(* is one without them); no ring of numbers wraps within a run.            *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets, TLC

CONSTANTS Kinds,       \* the kinds the node may be of, among "own" and "list"
          Nums,        \* as many numbers as keys the node has at once
          Putters,     \* how many threads of the node put
          MaxOnWay,    \* how many reliable messages are on their way at once
          MaxAside,    \* how many best effort ones
          MaxWaiting,  \* how many asks wait for the node at once
          FromStart,   \* the node's first message, heard with all after it, is proof as an answer is
          Before,      \* a value heard ahead of the ask is proof too, once the answer ended
          ReadsAside,  \* a best effort value is read as a reliable one is
          Confirm,     \* what makes proof of the value past the answer: "one", "two" values, or a
                       \* "final" of an ask made after it
          UniqueAsk,   \* no other node asks by this session's ids
          Overlap      \* a thread may let go of a handle that a put of another holds

VARIABLES kind,
          live, declaring, retracting, hand,              \* the node's table and its threads
          inbox, answer,                                  \* the asks it has yet to answer
          rel, aside, spoke,                              \* what is on its way; what went before the JOIN
          met, gap,                                       \* the session's gate; gap is not seen yet
          asked, whole, named, once, onceAsked,           \* what it knows of the last ask
          own, held,                                      \* what it holds proof of
          wrong                                           \* a value was handed under another's key

nodeV == <<kind, live, declaring, retracting, hand>>
askV == <<inbox, answer>>
wireV == <<rel, aside, spoke>>
knownV == <<asked, whole, named, once, onceAsked, own, held>>
vars == <<nodeV, askV, wireV, met, gap, knownV, wrong>>

Symmetry == Permutations(Nums)

NoAnswer == [on |-> FALSE, left |-> {}, last |-> FALSE]
Zero == [n \in Nums |-> 0]
Handles == 2

Init == /\ kind \in Kinds
        /\ live = Zero /\ declaring = Zero
        /\ retracting = {}
        /\ hand = Zero
        /\ inbox = <<>> /\ answer = NoAnswer
        /\ rel = <<>> /\ aside = 0 /\ spoke = FALSE
        /\ met = FALSE /\ gap = FALSE
        /\ asked = FALSE /\ whole = FALSE /\ named = FALSE
        /\ once = FALSE /\ onceAsked = FALSE
        /\ own = FALSE /\ held = FALSE
        /\ wrong = FALSE

(* What the node sends. A message is kept or lost as it is sent. *)

Silent == "nothing"     \* a message that is no proof for or against, and is not laid

Closed == rel # <<>> /\ rel[Len(rel)] = "key"

WithLost(q) == IF q # <<>> /\ q[Len(q)] = "lost" THEN q ELSE Append(q, "lost")

SendsReliably(m) ==
    IF ~met THEN spoke' = TRUE /\ UNCHANGED <<rel, aside>>
    ELSE /\ UNCHANGED <<spoke, aside>>
         /\ IF Closed THEN UNCHANGED rel
            ELSE /\ Len(rel) < MaxOnWay
                 /\ rel' \in {WithLost(rel), IF m = Silent THEN rel ELSE Append(rel, m)}

SendsAside ==
    /\ MaxAside > 0
    /\ IF ~met THEN spoke' = TRUE /\ UNCHANGED <<rel, aside>>
       ELSE /\ UNCHANGED <<rel, spoke>>
            /\ \/ UNCHANGED aside
               \/ aside < MaxAside /\ aside' = aside + 1

Mine == UNCHANGED <<met, gap, knownV, wrong>>

(* The node *)

Refs(n) == live[n] + declaring[n]

\* Nothing is left of the number: it stands for one the node never gave.
Unused(n) == /\ Refs(n) = 0 /\ hand[n] = 0
             /\ n \notin retracting /\ n \notin answer.left

InHand == Cardinality({<<n, i>> \in Nums \X (1..Putters) : i <= hand[n]})

\* A declare takes a number, or counts a handle more of a key that has one.
Register(n) ==
    /\ kind = "own"
    /\ Unused(n) \/ (Refs(n) > 0 /\ Refs(n) < Handles)
    /\ declaring' = [declaring EXCEPT ![n] = @ + 1]
    /\ UNCHANGED <<kind, live, retracting, hand, askV, wireV>>
    /\ Mine

\* It sends the KeyExpr, and has its handle.
Declared(n) ==
    /\ declaring[n] > 0
    /\ SendsReliably("key")
    /\ declaring' = [declaring EXCEPT ![n] = @ - 1]
    /\ live' = [live EXCEPT ![n] = @ + 1]
    /\ UNCHANGED <<kind, retracting, hand, askV>>
    /\ Mine

\* A put writes its key's number, and leaves in a later step.
TakePut(n) ==
    /\ InHand < Putters
    /\ kind = "list" \/ live[n] > 0
    /\ hand' = [hand EXCEPT ![n] = @ + 1]
    /\ UNCHANGED <<kind, live, declaring, retracting, askV, wireV>>
    /\ Mine

SendPut(n) ==
    /\ hand[n] > 0
    /\ SendsReliably("val") \/ SendsAside
    /\ hand' = [hand EXCEPT ![n] = @ - 1]
    /\ UNCHANGED <<kind, live, declaring, retracting, askV>>
    /\ Mine

Retract(n) ==
    /\ live[n] > 0
    /\ Overlap \/ hand[n] < live[n]
    /\ live' = [live EXCEPT ![n] = @ - 1]
    /\ retracting' = IF Refs(n) = 1 THEN retracting \cup {n} ELSE retracting
    /\ UNCHANGED <<kind, declaring, hand, askV, wireV>>
    /\ Mine

Undeclared(n) ==
    /\ n \in retracting
    /\ SendsReliably("key")
    /\ retracting' = retracting \ {n}
    /\ UNCHANGED <<kind, live, declaring, hand, askV>>
    /\ Mine

\* The answer goes by the table as it is now.
TakeAsk ==
    /\ ~answer.on /\ inbox # <<>>
    /\ LET ask == Head(inbox)
           keys == IF ask.keys /\ kind = "own" THEN {n \in Nums : Refs(n) > 0} ELSE {}
       IN answer' = [on |-> TRUE, left |-> keys, last |-> ask.last]
    /\ inbox' = Tail(inbox)
    /\ UNCHANGED <<nodeV, wireV>>
    /\ Mine

AnswerKey(n) ==
    /\ answer.on /\ n \in answer.left
    /\ SendsReliably("key")
    /\ answer' = [answer EXCEPT !.left = @ \ {n}]
    /\ UNCHANGED <<nodeV, inbox>>
    /\ Mine

AnswerEnds ==
    /\ answer.on /\ answer.left = {}
    /\ SendsReliably(IF answer.last THEN "final" ELSE Silent)
    /\ answer' = NoAnswer
    /\ UNCHANGED <<nodeV, inbox>>
    /\ Mine

(* Another node of the group asks for something that is no key, by an id of its own. *)

ForeignAsk ==
    /\ Len(inbox) < MaxWaiting
    /\ inbox' = Append(inbox, [keys |-> FALSE, last |-> ~UniqueAsk])
    /\ UNCHANGED <<nodeV, answer, wireV>>
    /\ Mine

(* The session *)

\* What was sent before the JOIN it is met by is not heard, and no number after it is passed over.
Meet == /\ ~met /\ met' = TRUE
        /\ whole' = (FromStart /\ ~spoke)
        /\ spoke' = FALSE
        /\ UNCHANGED <<nodeV, askV, rel, aside, gap, wrong>>
        /\ UNCHANGED <<asked, named, once, onceAsked, own, held>>

\* What is on its way as another ask is made: the end of an answer to the one before says nothing.
RECURSIVE Outdated(_)
Outdated(q) ==
    IF q = <<>> THEN <<>>
    ELSE LET rest == Outdated(Tail(q)) IN
         IF \/ Head(q) = "final"
            \/ Head(q) = "lost" /\ rest # <<>> /\ Head(rest) = "lost"
         THEN rest ELSE <<Head(q)>> \o rest

Ask == /\ met
       /\ asked' = TRUE
       /\ onceAsked' = (Confirm = "final" /\ once)
       /\ LET before == [i \in DOMAIN inbox |-> [inbox[i] EXCEPT !.last = FALSE]] IN
            \/ inbox' = before
            \/ /\ Len(inbox) < MaxWaiting
               /\ inbox' = Append(before, [keys |-> TRUE, last |-> TRUE])
       /\ answer' = [answer EXCEPT !.last = FALSE]
       /\ rel' = Outdated(rel)
       /\ UNCHANGED <<nodeV, aside, spoke, met, gap, wrong>>
       /\ UNCHANGED <<whole, named, once, own, held>>

\* A hole seen: no answer asked for before it is whole, and nothing is known of what follows.
Missed == /\ whole' = FALSE /\ asked' = FALSE /\ named' = FALSE
          /\ once' = FALSE /\ onceAsked' = FALSE

JoinTells == /\ met /\ gap /\ gap' = FALSE
             /\ Missed
             /\ UNCHANGED <<nodeV, askV, wireV, met, own, held, wrong>>

Hands == wrong' = (wrong \/ kind = "own")
Counts == UNCHANGED wrong

\* The next reliable message is lost: the next heard, or a JOIN, shows it. More may be lost behind it.
HearLost ==
    /\ met /\ rel # <<>> /\ Head(rel) = "lost"
    /\ rel' \in {Tail(rel), rel}
    /\ gap' = TRUE
    /\ UNCHANGED <<nodeV, askV, aside, spoke, met, knownV, wrong>>

\* It numbers its keys itself: nothing it says is read by the list from here on.
HearKey ==
    /\ met /\ rel # <<>> /\ Head(rel) = "key"
    /\ own' = TRUE /\ held' = FALSE
    /\ live' = Zero /\ declaring' = Zero /\ retracting' = {} /\ hand' = Zero
    /\ inbox' = <<>> /\ answer' = NoAnswer
    /\ rel' = <<>> /\ aside' = 0 /\ spoke' = FALSE
    /\ met' = FALSE /\ gap' = FALSE
    /\ Missed
    /\ UNCHANGED <<kind, wrong>>

HearFinal ==
    /\ met /\ rel # <<>> /\ Head(rel) = "final"
    /\ rel' = Tail(rel)
    /\ gap' = FALSE
    /\ LET ends == asked /\ ~gap IN
         /\ whole' = ((whole /\ ~gap) \/ ends)
         /\ held' = (held \/ (ends /\ ((Before /\ named) \/ (Confirm = "final" /\ onceAsked))))
    /\ asked' = FALSE
    /\ named' = (named /\ ~gap)
    /\ once' = (once /\ ~gap)
    /\ onceAsked' = (onceAsked /\ ~gap)
    /\ UNCHANGED <<nodeV, askV, aside, spoke, met, own>>
    /\ Counts

HearValue ==
    /\ met /\ rel # <<>> /\ Head(rel) = "val"
    /\ rel' = Tail(rel)
    /\ gap' = FALSE
    /\ LET w == whole /\ ~gap
           on == once /\ ~gap
           proof == w /\ (Confirm = "one" \/ (Confirm = "two" /\ on))
       IN /\ whole' = w
          /\ named' = (Before /\ ((named /\ ~gap) \/ ~w))
          /\ once' = (Confirm # "one" /\ (on \/ w))
          /\ held' = (held \/ proof)
          /\ IF held \/ proof THEN Hands ELSE Counts
    /\ asked' = (asked /\ ~gap)
    /\ onceAsked' = (onceAsked /\ ~gap)
    /\ UNCHANGED <<nodeV, askV, aside, spoke, met, own>>

HearAside ==
    /\ met /\ aside > 0
    /\ aside' = aside - 1
    /\ IF held \/ (ReadsAside /\ whole) THEN Hands ELSE Counts
    /\ UNCHANGED <<nodeV, askV, rel, spoke, met, gap, knownV>>

Next == /\ ~own
        /\ \/ \E n \in Nums : \/ Register(n) \/ Declared(n) \/ Retract(n) \/ Undeclared(n)
                              \/ AnswerKey(n) \/ TakePut(n) \/ SendPut(n)
           \/ TakeAsk \/ AnswerEnds \/ ForeignAsk
           \/ Meet \/ Ask \/ JoinTells
           \/ HearLost \/ HearKey \/ HearFinal \/ HearValue \/ HearAside

Spec == Init /\ [][Next]_vars

(* No value of a node that numbers its own keys is handed by the list. *)
NoWrongKey == ~wrong

(* Expected to fail: that a list node met late is never read, past a hole or before one. *)
NeverReadLate == ~(kind = "list" /\ held /\ ~whole)
=============================================================================
