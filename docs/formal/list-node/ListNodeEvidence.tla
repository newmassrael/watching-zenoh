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
(* Taken as given: the Interest's id is the session's own (32 bits: a mark *)
(* bit, 20 of a hash of the session's id and 11 counted; UniqueAsk = FALSE *)
(* is one without them); no ring of numbers wraps within a run.            *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS Kinds,       \* the kinds the node may be of, among "own" and "list"
          Nums,        \* the numbers of the list, 1..k; a node of its own gives the same
          Putters,     \* the threads of the node that put
          MaxSends,    \* how many reliable messages the node sends
          MaxAside,    \* how many best effort ones
          MaxAsks,     \* how many times the session asks
          FromStart,   \* the node's first message, heard with all after it, is proof as an answer is
          Before,      \* a value heard ahead of the ask is proof too, once the answer ended
          ReadsAside,  \* a best effort value is read as a reliable one is
          Confirm,     \* what makes proof of the value past the answer: "one", "two" values, or a
                       \* "final" of an ask made after it
          UniqueAsk,   \* no other node asks by this session's ids
          Overlap      \* a thread may let go of a handle that a put of another holds

VARIABLES kind,
          next, refs, live, declaring, retracting, hand, \* the node's table and its threads
          inbox, answer,                                  \* the asks it has yet to answer
          rel, aside, sends, asides,                      \* what is on its way, and how much was sent
          foreign,                                        \* whether another node asked
          met, gap,                                       \* the session's gate; gap is not seen yet
          nask, asked, whole, named, once, onceAsked,     \* what it knows of the last ask
          own, held,                                      \* what it holds proof of
          wrong                                           \* a value was handed under another's key

nodeV == <<kind, next, refs, live, declaring, retracting, hand>>
askV == <<inbox, answer, foreign>>
wireV == <<rel, aside, sends, asides>>
knownV == <<nask, asked, whole, named, once, onceAsked, own, held>>
vars == <<nodeV, askV, wireV, met, gap, knownV, wrong>>

NoAnswer == [on |-> FALSE, left |-> {}, id |-> 0]
Zero == [n \in Nums |-> 0]
Handles == 2

Init == /\ kind \in Kinds
        /\ next = 1
        /\ refs = Zero /\ live = Zero /\ declaring = Zero
        /\ retracting = {}
        /\ hand = [p \in Putters |-> 0]
        /\ inbox = <<>> /\ answer = NoAnswer /\ foreign = FALSE
        /\ rel = <<>> /\ aside = <<>> /\ sends = 0 /\ asides = 0
        /\ met = FALSE /\ gap = FALSE
        /\ nask = 0 /\ asked = FALSE /\ whole = FALSE /\ named = FALSE
        /\ once = FALSE /\ onceAsked = FALSE
        /\ own = FALSE /\ held = FALSE
        /\ wrong = FALSE

(* What the node sends. A message is kept or lost as it is sent. *)

Lost == [t |-> "lost", n |-> 0]

SendsReliably(m) == /\ sends < MaxSends
                    /\ sends' = sends + 1
                    /\ rel' \in {Append(rel, m), Append(rel, Lost)}
                    /\ UNCHANGED <<aside, asides>>

SendsAside(m) == /\ asides < MaxAside
                 /\ asides' = asides + 1
                 /\ aside' \in {Append(aside, m), aside}
                 /\ UNCHANGED <<rel, sends>>

Mine == UNCHANGED <<met, gap, knownV, wrong>>

(* The node *)

\* A declare takes a number, or counts a handle more of a key that has one.
Register(n) ==
    /\ kind = "own"
    /\ \/ n = next /\ next' = next + 1
       \/ refs[n] > 0 /\ refs[n] < Handles /\ UNCHANGED next
    /\ refs' = [refs EXCEPT ![n] = @ + 1]
    /\ declaring' = [declaring EXCEPT ![n] = @ + 1]
    /\ UNCHANGED <<kind, live, retracting, hand, askV, wireV>>
    /\ Mine

\* It sends the KeyExpr, and has its handle.
Declared(n) ==
    /\ declaring[n] > 0
    /\ SendsReliably([t |-> "decl", n |-> n])
    /\ declaring' = [declaring EXCEPT ![n] = @ - 1]
    /\ live' = [live EXCEPT ![n] = @ + 1]
    /\ UNCHANGED <<kind, next, refs, retracting, hand, askV>>
    /\ Mine

\* A put writes its key's number, and leaves in a later step.
TakePut(p, n) ==
    /\ hand[p] = 0
    /\ kind = "list" \/ live[n] > 0
    /\ hand' = [hand EXCEPT ![p] = n]
    /\ UNCHANGED <<kind, next, refs, live, declaring, retracting, askV, wireV>>
    /\ Mine

SendPut(p) ==
    /\ hand[p] # 0
    /\ LET m == [t |-> "val", n |-> hand[p]] IN SendsReliably(m) \/ SendsAside(m)
    /\ hand' = [hand EXCEPT ![p] = 0]
    /\ UNCHANGED <<kind, next, refs, live, declaring, retracting, askV>>
    /\ Mine

Retract(n) ==
    /\ live[n] > 0
    /\ Overlap \/ Cardinality({p \in Putters : hand[p] = n}) < live[n]
    /\ live' = [live EXCEPT ![n] = @ - 1]
    /\ refs' = [refs EXCEPT ![n] = @ - 1]
    /\ retracting' = IF refs[n] = 1 THEN retracting \cup {n} ELSE retracting
    /\ UNCHANGED <<kind, next, declaring, hand, askV, wireV>>
    /\ Mine

Undeclared(n) ==
    /\ n \in retracting
    /\ SendsReliably([t |-> "undecl", n |-> n])
    /\ retracting' = retracting \ {n}
    /\ UNCHANGED <<kind, next, refs, live, declaring, hand, askV>>
    /\ Mine

\* The answer goes by the table as it is now.
TakeAsk ==
    /\ ~answer.on /\ inbox # <<>>
    /\ LET ask == Head(inbox)
           keys == IF ask.keys /\ kind = "own" THEN {n \in Nums : refs[n] > 0} ELSE {}
       IN answer' = [on |-> TRUE, left |-> keys, id |-> ask.id]
    /\ inbox' = Tail(inbox)
    /\ UNCHANGED <<nodeV, foreign, wireV>>
    /\ Mine

AnswerKey(n) ==
    /\ answer.on /\ n \in answer.left
    /\ SendsReliably([t |-> "decl", n |-> n])
    /\ answer' = [answer EXCEPT !.left = @ \ {n}]
    /\ UNCHANGED <<nodeV, inbox, foreign>>
    /\ Mine

AnswerEnds ==
    /\ answer.on /\ answer.left = {}
    /\ SendsReliably([t |-> "final", n |-> answer.id])
    /\ answer' = NoAnswer
    /\ UNCHANGED <<nodeV, inbox, foreign>>
    /\ Mine

(* Another node of the group asks for something that is no key, by an id of its own. *)

ForeignAsk ==
    /\ ~foreign /\ foreign' = TRUE
    /\ \E id \in (IF UniqueAsk THEN {0} ELSE 1..MaxAsks) :
           inbox' = Append(inbox, [id |-> id, keys |-> FALSE])
    /\ UNCHANGED <<nodeV, answer, wireV>>
    /\ Mine

(* The session *)

\* What was sent before the JOIN it is met by is not heard, and no number after it is passed over.
Meet == /\ ~met /\ met' = TRUE
        /\ whole' = (FromStart /\ sends = 0 /\ asides = 0)
        /\ rel' = <<>> /\ aside' = <<>>
        /\ UNCHANGED <<nodeV, askV, sends, asides, gap, wrong>>
        /\ UNCHANGED <<nask, asked, named, once, onceAsked, own, held>>

Ask == /\ met /\ ~own /\ nask < MaxAsks
       /\ nask' = nask + 1
       /\ asked' = TRUE
       /\ onceAsked' = once
       /\ inbox' \in {Append(inbox, [id |-> nask + 1, keys |-> TRUE]), inbox}
       /\ UNCHANGED <<nodeV, answer, foreign, wireV, met, gap, wrong>>
       /\ UNCHANGED <<whole, named, once, own, held>>

\* A hole seen: no answer asked for before it is whole, and nothing is known of what follows.
Missed == /\ whole' = FALSE /\ asked' = FALSE /\ named' = FALSE
          /\ once' = FALSE /\ onceAsked' = FALSE

JoinTells == /\ met /\ gap /\ gap' = FALSE
             /\ Missed
             /\ UNCHANGED <<nodeV, askV, wireV, met, nask, own, held, wrong>>

Hands == wrong' = (wrong \/ kind = "own")
Counts == UNCHANGED wrong

\* The next reliable message, one before it lost or not.
Hear ==
    /\ met /\ rel # <<>>
    /\ rel' = Tail(rel)
    /\ UNCHANGED <<nodeV, askV, aside, sends, asides, met, nask>>
    /\ LET m == Head(rel)
           w == whole /\ ~gap
           a == asked /\ ~gap
           nm == named /\ ~gap
           on == once /\ ~gap
           oa == onceAsked /\ ~gap
       IN CASE m.t = "lost" ->
                 /\ gap' = TRUE
                 /\ UNCHANGED <<asked, whole, named, once, onceAsked, own, held, wrong>>
            [] m.t \in {"decl", "undecl"} ->
                 /\ gap' = FALSE
                 /\ own' = TRUE /\ held' = FALSE
                 /\ asked' = a /\ whole' = w /\ named' = nm /\ once' = on /\ onceAsked' = oa
                 /\ Counts
            [] m.t = "final" ->
                 /\ gap' = FALSE
                 /\ LET ends == a /\ m.n = nask IN
                      /\ whole' = (w \/ ends)
                      /\ asked' = (a /\ ~ends)
                      /\ held' = (held \/ (~own /\ ends /\ ((Before /\ nm) \/
                                                            (Confirm = "final" /\ oa))))
                 /\ named' = nm /\ once' = on /\ onceAsked' = oa
                 /\ UNCHANGED own
                 /\ Counts
            [] m.t = "val" ->
                 /\ gap' = FALSE
                 /\ asked' = a /\ whole' = w /\ onceAsked' = oa
                 /\ named' = (nm \/ ~w)
                 /\ once' = (on \/ w)
                 /\ UNCHANGED own
                 /\ IF own THEN Counts /\ UNCHANGED held
                    ELSE IF held THEN Hands /\ UNCHANGED held
                    ELSE IF w /\ (Confirm = "one" \/ (Confirm = "two" /\ on))
                         THEN Hands /\ held' = TRUE
                         ELSE Counts /\ UNCHANGED held

HearAside ==
    /\ met /\ aside # <<>>
    /\ aside' = Tail(aside)
    /\ IF ~own /\ (held \/ (ReadsAside /\ whole)) THEN Hands ELSE Counts
    /\ UNCHANGED <<nodeV, askV, rel, sends, asides, met, gap, knownV>>

Next == \/ \E n \in Nums : \/ Register(n) \/ Declared(n) \/ Retract(n) \/ Undeclared(n)
                           \/ AnswerKey(n) \/ (\E p \in Putters : TakePut(p, n))
        \/ \E p \in Putters : SendPut(p)
        \/ TakeAsk \/ AnswerEnds \/ ForeignAsk
        \/ Meet \/ Ask \/ JoinTells \/ Hear \/ HearAside

Spec == Init /\ [][Next]_vars

(* No value of a node that numbers its own keys is handed by the list. *)
NoWrongKey == ~wrong

(* Expected to fail: that a list node met late is never read, past a hole or before one. *)
NeverReadLate == ~(kind = "list" /\ held /\ ~whole)
=============================================================================
