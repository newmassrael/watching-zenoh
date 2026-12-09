------------------------------------ MODULE WzApi ------------------------------------
(***************************************************************************)
(* What a program of wz's C API may rely on of one session, whole: the life *)
(* of what it declares (EntityLifecycleService) and what its callbacks are  *)
(* given (WzApiService), joined at the calls the two share. Each step of    *)
(* this module is a step of both, or of one with the other unchanged, so   *)
(* every behaviour of it is one of each (RefinesLife, RefinesData). It is  *)
(* the mapping of the API promise's samples and queries onto the life      *)
(* promise that docs/formal/README.md says was not written.                *)
(*                                                                         *)
(* Its promise (ApiRefines) is WzApiService's with the life's beside it:   *)
(* ApiService and DELIVERED, and EntityLifecycleService. That every        *)
(* behaviour is one of WzApiService is checked as well (RefinesData).      *)
(*                                                                         *)
(* Where the two meet:                                                     *)
(*   a declaration (and a get) is taken by both at once, and refused by    *)
(*     the life alone once a close has begun;                              *)
(*   an undeclaration or a close begins in the life and ENDS in the data   *)
(*     when it returns: the data's subscriber is gone, its session closed, *)
(*     at the point after which the life lets no callback run;             *)
(*   a callback begins in the life as the data gives it what it carries:   *)
(*     a sample (Deliver), a query (QCall), a reply (Receive), or a        *)
(*     liveliness telling; a telling the data made to several liveliness   *)
(*     subscribers at once is begun by each subscriber's callback in turn  *)
(*     (untold);                                                           *)
(*   a get's end (its Final or its timeout) is both the life's GetEnd and  *)
(*     the data's, and its closure's drop is the life's alone.             *)
(* Everything else is a step of one: the network, the puts, the queries   *)
(* and replies on the wire, the settle are the data's; the closure drops   *)
(* and a callback's return the life's. A publisher or a token the session  *)
(* ended at its close is ended in the data afterwards (DataCatchUp), since *)
(* PicoApiService ends neither at the close.                               *)
(*                                                                         *)
(* An entity of another session (a publisher, a token, a get reaching this *)
(* session's queryables, a queryable answering its gets) is in the data    *)
(* only, its life never begun here (Elsewhere).                            *)
(***************************************************************************)
EXTENDS WzApiService, FiniteSets

CONSTANTS Threads,      \* the threads that call the API or run its callbacks
          MaxDepth,     \* calls one thread may be inside of
          InsideWaits,  \* EntityLifecycleService's form; FALSE is the promise
          ProgramOrder  \* the program makes no two threads wait for each other

VARIABLES lsession, life, handle, stack, drops, said, cause, \* EntityLifecycleService's
          untold  \* <<l, t, kind>>: told by the data, l's callback not yet begun

L == INSTANCE EntityLifecycleService
       WITH session <- lsession,
            Decls <- Subs \cup Queryables \cup LSubs,
            Gets <- Queries,
            Plain <- Pubs \cup Tokens

dataV == <<vars, wzV>>
lifeV == <<lsession, life, handle, stack, drops, said, cause>>
apiVars == <<dataV, lifeV, untold>>

\* A step of PicoApiService, wz's variables as they are.
Data(A) == A /\ UNCHANGED wzV
\* Never declared by this session: an entity of another, in the data alone.
Elsewhere(e) == life[e] = "none"

ApiInit == WzInit /\ L!Init /\ untold = {}

(* The steps both take *)

DataDeclare(e) ==
    CASE e \in Subs -> Data(DeclareSub(e))
      [] e \in Queryables -> Data(DeclareQbl(e))
      [] e \in LSubs -> Data(DeclareLSub(e))
      [] e \in Queries -> Data(Issue(e))
      [] e \in Pubs -> Data(DeclarePub(e))
      [] e \in Tokens -> Data(DeclareTok(e))

\* A declaration or a get: taken by both while the life's session is open, else refused by
\* the life alone.
Declare(t, e) ==
    /\ L!Declare(t, e)
    /\ IF lsession = "open" THEN DataDeclare(e) ELSE UNCHANGED dataV
    /\ UNCHANGED untold

\* An undeclaration begins. A publisher's or a token's returns at once, and ends it in the
\* data when the life ended it then.
Undeclare(t, e) ==
    /\ L!Undeclare(t, e)
    /\ IF e \in Pubs \cup Tokens /\ handle[e] = "held" /\ life[e] = "live"
       THEN Data(IF e \in Pubs THEN UndeclarePub(e) ELSE UndeclareTok(e))
       ELSE UNCHANGED dataV
    /\ UNCHANGED untold

BeginClose(t) == L!BeginClose(t) /\ UNCHANGED <<dataV, untold>>

DataEnd(e) ==
    CASE e \in Subs -> WzUndeclareSub(e)
      [] e \in Queryables -> Data(UndeclareQbl(e))
      [] e \in LSubs -> Data(UndeclareLSub(e))

\* An undeclaration or a close returns: the data's end of what it ended, at the point after
\* which the life runs no callback of it.
ReturnWait(t) ==
    /\ L!ReturnWait(t)
    /\ LET f == L!Top(t) IN
       IF f.k = "close"
       THEN IF session = "open" THEN WzClose ELSE UNCHANGED dataV
       ELSE IF cause[f.e] = "undeclare" THEN DataEnd(f.e) ELSE UNCHANGED dataV
    /\ UNCHANGED untold

Told(tk, kind) == {<<l, tk, kind>> : l \in {l \in LSubs : MayCall(lsub[l])}}

\* A callback of r begins on thread t, given what the data hands it.
CallSample(t, s, x, i) ==
    /\ x[1] = s /\ L!CallBegin(t, s) /\ WzDeliver(x, i) /\ UNCHANGED untold
CallQuery(t, q, r) ==
    /\ L!CallBegin(t, q) /\ Data(QCall(r, q)) /\ UNCHANGED untold
CallReply(t, g) ==
    /\ L!CallBegin(t, g) /\ Data(Receive(g)) /\ UNCHANGED untold
CallLiveliness(t, l, tk, kind) ==
    /\ <<l, tk, kind>> \in untold
    /\ L!CallBegin(t, l)
    /\ untold' = untold \ {<<l, tk, kind>>}
    /\ UNCHANGED dataV

CallEnd(t) == L!CallEnd(t) /\ UNCHANGED <<dataV, untold>>

Drop(r) == L!Drop(r) /\ UNCHANGED <<dataV, untold>>

\* A get of this session ends: at its Final, or at its timeout.
GetEnd(g, c) ==
    /\ L!GetEnd(g, c)
    /\ IF c = "final" THEN Data(EndAtFinal(g)) ELSE Data(Timeout(g))
    /\ UNCHANGED untold

(* The steps of the data alone *)

\* A liveliness telling, begun by each told subscriber's callback in turn.
Telling(tk) ==
    /\ \/ Data(Appear(tk)) /\ untold' = untold \cup Told(tk, "put")
       \/ Data(Vanish(tk)) /\ untold' = untold \cup Told(tk, "del")
    /\ UNCHANGED lifeV

\* Another session's entities, and what reaches this one through the network.
Elsewhere1(e) ==
    /\ Elsewhere(e)
    /\ \/ e \in Pubs /\ Data(DeclarePub(e) \/ UndeclarePub(e))
       \/ e \in Tokens /\ Data(DeclareTok(e) \/ UndeclareTok(e))
       \/ e \in Queries /\ Data(Issue(e) \/ EndAtFinal(e) \/ Timeout(e))
       \/ e \in Queryables /\ Data(DeclareQbl(e) \/ UndeclareQbl(e)
                                   \/ \E r \in Queries : QCall(r, e))

\* A publisher or a token the life ended at the close, ended in the data.
DataCatchUp(e) ==
    /\ life[e] = "ended"
    /\ \/ e \in Pubs /\ Data(UndeclarePub(e))
       \/ e \in Tokens /\ Data(UndeclareTok(e))

DataAlone ==
    /\ \/ Data(Open) \/ Data(Reconnect) \/ WzBreak \/ Settle
       \/ \E p \in Pubs, k \in Keys, c \in Classes : WzPut(p, k, c)
       \/ \E r \in Queries : Data(QArrive(r) \/ QRefuse(r) \/ QReply(r) \/ QFinish(r))
       \/ \E e \in Pubs \cup Tokens \cup Queries \cup Queryables : Elsewhere1(e)
       \/ \E e \in Pubs \cup Tokens : DataCatchUp(e)
    /\ UNCHANGED <<lifeV, untold>>

ApiNext ==
    \/ \E t \in Threads :
          \/ \E e \in Subs \cup Queryables \cup LSubs \cup Queries \cup Pubs \cup Tokens : Declare(t, e)
          \/ \E e \in Subs \cup Queryables \cup LSubs \cup Pubs \cup Tokens : Undeclare(t, e)
          \/ BeginClose(t) \/ ReturnWait(t) \/ CallEnd(t)
          \/ \E x \in Ways : \E i \in 1..Len(pending[x]) : CallSample(t, x[1], x, i)
          \/ \E q \in Queryables, r \in Queries : CallQuery(t, q, r)
          \/ \E g \in Queries : CallReply(t, g)
          \/ \E l \in LSubs, tk \in Tokens, kind \in {"put", "del"} : CallLiveliness(t, l, tk, kind)
    \/ \E r \in Subs \cup Queryables \cup LSubs \cup Queries : Drop(r)
    \/ \E g \in Queries, c \in {"final", "timeout"} : GetEnd(g, c)
    \/ \E tk \in Tokens : Telling(tk)
    \/ DataAlone

ApiSpec == ApiInit /\ [][ApiNext]_apiVars

\* Checked as properties: every behaviour is one of each promise.
RefinesData == WzSpec
RefinesLife == L!Spec

\* The promise of one session of wz's C API: WzApiService's, and the life's.
ApiRefines == WzRefines /\ RefinesLife

(***************************************************************************)
(* Mutants. Each is a step that a configuration which must fail puts in    *)
(* place of one of this module's (TLC's "<-"), declared there "against"    *)
(* it; no step here reads one.                                             *)
(***************************************************************************)
\* For CallSample: the life's guard taken off, so a sample's callback begins on a row whose end
\* began.
CallSampleAfterEnd(t, s, x, i) ==
    /\ x[1] = s /\ L!Free(t) /\ Len(stack[t]) < MaxDepth
    /\ stack' = [stack EXCEPT ![t] = Append(@, L!Frame("call", s))]
    /\ UNCHANGED <<lsession, life, handle, drops, said, cause>>
    /\ WzDeliver(x, i) /\ UNCHANGED untold

\* For CallSample: the joint that does not pay, a delivery that leaves what it gave owed.
CallSampleUnpaid(t, s, x, i) ==
    /\ x[1] = s /\ L!CallBegin(t, s) /\ Data(Deliver(x, i)) /\ UNCHANGED untold

=============================================================================
