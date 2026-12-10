---- MODULE AppTransportEndCause ----
(***************************************************************************)
(* Why a link ended, over the table of AppTransport: the cause each reach  *)
(* of the session tells of a link's end (a read that meets it, a write     *)
(* that meets it, and the link events listener, which is told the cause    *)
(* the session's loss of the link was first noted with).                  *)
(*                                                                         *)
(* The table decides the cause once, in the step that ends a link that     *)
(* carried (crates/wz-session-core/src/app_link_table.rs, Link::drive and   *)
(* end_of): the program's close, an open it refused and a send it answered *)
(* closed as the peer's close; a send it failed, or a datagram it cut, as  *)
(* a failure with no number; a close the program made with a cause         *)
(* (zext_transport_failed, which states and closes in one step) as that    *)
(* cause. The session's own close decides none: the session knows why it  *)
(* closed, and no reach of a link it let go reads the table. Every reach    *)
(* reads the one decided cause (AppLinkTable::end_cause), so what is told  *)
(* does not depend on which reach meets the end first.                     *)
(*                                                                         *)
(* A superposition: the variables here are read by no step of the table,   *)
(* every step of NextEC is a step of AppTransport's Next or leaves its      *)
(* variables as they were, and the modules of proof/ stand as they are.    *)
(*                                                                         *)
(* Parts, constants a configuration sets FALSE and must fail without:     *)
(*   EndByEvent: every reach tells the cause the table decided. Without   *)
(*   it each reach picks its own, as a stream's did before 2026-12-02: a    *)
(*   read that meets the end the peer's close, a write that meets it a      *)
(*   failure with no number, a stated cause by both; the listener is told *)
(*   whichever came first.                                                 *)
(*   DecideOnce: the cause is decided in the step that ends a link that    *)
(*   carried, and in no step after it. Without it a later step that ends  *)
(*   the link again (the program's close of a link the peer closed)        *)
(*   decides anew (DecidedOnce).                                           *)
(*   DecideAtEnd: a step decides only when it ends the link. Without it a  *)
(*   send answered on a link it leaves carrying decides a cause of a link *)
(*   still up (DecidedOnEnd).                                              *)
(*   EveryEndDecides: every step that ends a link decides. Without it an   *)
(*   open the program refused ends its link with no cause                  *)
(*   (EndDecidedWhileHeld).                                                *)
(***************************************************************************)
EXTENDS AppTransport

CONSTANTS
    \* @type: Bool;
    EndByEvent,
    \* @type: Bool;
    DecideOnce,
    \* @type: Bool;
    DecideAtEnd,
    \* @type: Bool;
    EveryEndDecides

ASSUME {EndByEvent, DecideOnce, DecideAtEnd, EveryEndDecides} \subseteq BOOLEAN

\* The peer's close, a failure with no number, and the cause the program stated.
Causes == {"peer", "failure", "stated"}
NoCause == "none"

\* Where a link carries: the table's carried, the machine neither closing nor closed.
Carrying == {"Opening", "Open", "Blocked"}

VARIABLES
    \* the cause the table decided for each link's end (Link::ended, with the stated cause)
    \* @type: Str -> Str;
    decided,
    \* the causes the reads and the writes of the session told of each link's end
    \* @type: Str -> Set(Str);
    told,
    \* the first cause told of each link's end: what the session's loss of the link is noted with
    \* @type: Str -> Str;
    first,
    \* what the link events listener was told in the link's DELETE
    \* @type: Str -> Str;
    heard,
    \* the link was up: the session holds it as a link of its own only from then (a dial whose
    \* open the program refused is a refused open, and no reach of the session meets it)
    \* @type: Str -> Bool;
    wasUp

ecV == <<decided, told, first, heard, wasUp>>
allVars == <<vars, ecV>>

TypeEC ==
    /\ decided \in [Links -> Causes \cup {NoCause}]
    /\ told \in [Links -> SUBSET Causes]
    /\ first \in [Links -> Causes \cup {NoCause}]
    /\ heard \in [Links -> Causes \cup {NoCause}]
    /\ wasUp \in [Links -> BOOLEAN]

InitEC ==
    /\ Init
    /\ decided = [l \in Links |-> NoCause]
    /\ told = [l \in Links |-> {}]
    /\ first = [l \in Links |-> NoCause]
    /\ heard = [l \in Links |-> NoCause]
    /\ wasUp = [l \in Links |-> FALSE]

\* The step ends link l, which carried, for cause c: c is decided, once.
Decide(l, c) ==
    decided' = [decided EXCEPT ![l] = IF /\ DecideOnce => (@ = NoCause /\ m[l] \in Carrying)
                                         /\ DecideAtEnd => m'[l] \notin Carrying
                                      THEN c ELSE @]

\* What a send's answer ends its link for: a failed send, or a datagram cut short, as a failure
\* with no number; a send answered closed as the peer's close.
AnswerCause(t) ==
    IF t.ans = "failed" \/ (t.ans = "took" /\ t.k < t.n) THEN "failure" ELSE "peer"

\* The steps of the table that may end a link, each deciding why.
Ending ==
    \/ \E l \in Links :
          \/ ProgramClosed(l) /\ \E c \in {"peer", "stated"} : Decide(l, c)
          \/ OpenHeard(l) /\ IF EveryEndDecides THEN Decide(l, "peer") ELSE UNCHANGED decided
    \/ \E w \in Writers :
          \/ SendAnswered(w) /\ Decide(tk[w].l, AnswerCause(tk[w]))
          \/ CoopSendAnswered(w) /\ Decide(tk[w].l, AnswerCause(tk[w]))

\* Every other step of Next.
NotEnding ==
    \/ \E l \in Links :
          \/ Reserve(l) \/ Write(l) \/ OpenCall(l) \/ SessionRead(l)
          \/ Release(l) \/ HostTakeClose(l) \/ HostTakeDrained(l)
          \/ ProgramOpenReturns(l) \/ ProgramCloseReturns(l) \/ ProgramDrainedReturns(l)
          \/ Connected(l) \/ Writable(l) \/ Hand(l)
          \/ Accept(l) \/ TakeAccept(l)
          \/ \E w \in Writers : BeginSend(w, l)
    \/ HostCall
    \/ \E w \in Writers : ProgramSendReturns(w)
    \/ \E w \in Writers : CoopBeginSend(w) \/ GiveBack(w)
    \/ \E w \in Writers, l \in Links : Lend(w, l)

(***************************************************************************)
(* The reaches of the session that meet a link's end, on a link it holds   *)
(* and has not let go.                                                     *)
(***************************************************************************)
Meets(l) == Held(l) /\ wasUp[l] /\ ~released[l] /\ ~waiting[l] /\ m[l] \notin Carrying

\* What a read and a write tell. Without EndByEvent each picks its own: the stream's end read as
\* the peer's close, a write refused as a failure with no number, a stated cause by both.
ReadCause(l) ==
    IF EndByEvent THEN decided[l] ELSE IF decided[l] = "stated" THEN "stated" ELSE "peer"
WriteCause(l) ==
    IF EndByEvent THEN decided[l] ELSE IF decided[l] = "stated" THEN "stated" ELSE "failure"

Tell(l, c) ==
    /\ told' = [told EXCEPT ![l] = @ \cup {c}]
    /\ first' = [first EXCEPT ![l] = IF @ = NoCause THEN c ELSE @]
    /\ UNCHANGED <<vars, decided, heard, wasUp>>

\* A read meets the end once the bytes the table took are read.
ReadEnd(l) == Meets(l) /\ read[l] = handed[l] /\ Tell(l, ReadCause(l))

\* A write meets the end: the table refuses the send, or heard the answer that ended the link.
WriteEnd(l) == Meets(l) /\ l \notin Listeners /\ Tell(l, WriteCause(l))

\* The link events listener's DELETE, told the cause the loss was first noted with.
ListenerEnd(l) ==
    /\ Meets(l) /\ first[l] # NoCause /\ heard[l] = NoCause
    /\ heard' = [heard EXCEPT ![l] = first[l]]
    /\ UNCHANGED <<vars, decided, told, first, wasUp>>

\* A step of the table marks the links it leaves up.
MarkUp == wasUp' = [l \in Links |-> wasUp[l] \/ m'[l] \in {"Open", "Blocked"}]

NextEC ==
    \/ Ending /\ MarkUp /\ UNCHANGED <<told, first, heard>>
    \/ NotEnding /\ MarkUp /\ UNCHANGED <<decided, told, first, heard>>
    \/ \E l \in Links : ReadEnd(l) \/ WriteEnd(l) \/ ListenerEnd(l)

SpecEC == InitEC /\ [][NextEC]_allVars

(***************************************************************************)
(* What it states                                                         *)
(***************************************************************************)
\* Every reach tells the cause the table decided for the end, and the listener hears it.
EndToldAsDecided ==
    \A l \in Links : told[l] \subseteq {decided[l]} /\ heard[l] \in {NoCause, decided[l]}

\* A link the session holds that has ended has a decided cause (no step that ends a link is left
\* out of Ending), and a cause is decided only of a link that has ended.
EndDecidedWhileHeld ==
    \A l \in Links : (Held(l) /\ ~released[l] /\ m[l] \notin Carrying /\ m[l] # "None")
                        => decided[l] # NoCause
DecidedOnEnd == \A l \in Links : decided[l] # NoCause => m[l] \notin Carrying

\* Once decided, the cause is never decided again.
DecidedOnce == [][\A l \in Links : decided[l] # NoCause => decided'[l] = decided[l]]_allVars

(***************************************************************************)
(* Mutants. Each is a step that a configuration which must fail puts in    *)
(* place of one of this module's (TLC's "<-"), declared there "against"    *)
(* it; no step here reads one.                                             *)
(***************************************************************************)
\* For Decide: the end recorded with a cause no reach of the session names.
DecideUnnamed(l, c) ==
    decided' = [decided EXCEPT ![l] = IF /\ DecideOnce => (@ = NoCause /\ m[l] \in Carrying)
                                         /\ DecideAtEnd => m'[l] \notin Carrying
                                      THEN "unnamed" ELSE @]
====
