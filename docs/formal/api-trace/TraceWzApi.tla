---------------------------------- MODULE TraceWzApi ----------------------------------
(***************************************************************************)
(* Trace validation of wz's C API: a run's trace, as the library's         *)
(* api-trace door records it, projected on one session by                  *)
(* scripts/lib/api_trace_check.py, is accepted when the whole of it is a   *)
(* behaviour of WzApi (Cirstea, Kuppe, Loillier and Merz, SEFM 2024).      *)
(*                                                                         *)
(* l indexes the trace. Each recorded event is one step of WzApi or none   *)
(* of it (Recorded); between two recorded events come the steps the trace  *)
(* does not record (Hidden): the effect of a call between its begin and    *)
(* its return, a get's end, the network's steps, and the entities of other *)
(* sessions as the data sees them. A hidden step is taken only when the    *)
(* next event needs it, which takes behaviours away and adds none, so a    *)
(* trace this accepts WzApi accepts.                                       *)
(*                                                                         *)
(* Trace is a sequence of records, every field present: ev, op (the call  *)
(* a begin or a return is of), th, e, own                                  *)
(* (the event is the projected session's), rc (ok, closed, unknown,        *)
(* other, or "" where the call answers nothing), p, k, c (a put's          *)
(* publisher, key and class), d (a digest of what a put, a get, a reply or *)
(* a callback carries), h (a query a queryable was handed), tk and kind (a *)
(* liveliness telling), up (a link's state).                              *)
(*                                                                         *)
(* A CLOSED trace is of a process whose sessions hear from no other: every *)
(* put, get and token they see is one of the trace's, and the environment *)
(* adds none. In an open trace, another process may put, get and hold a    *)
(* token the trace does not record, and a hidden step stands for it.      *)
(*                                                                         *)
(* TraceAccepted is checked as an invariant: TLC finding it violated means *)
(* some behaviour took every event, so the trace is accepted.              *)
(***************************************************************************)
EXTENDS WzApi, TLC

CONSTANTS Trace,    \* the events, in order
          Meets,    \* <<k, s>>: key k intersects the key expression of subscriber s
          Handles,  \* the queries the trace's queryables were handed
          EnvQbl,   \* the queryable of another session that answers a get of this one
          EnvPub,   \* the publisher of another process, in an open world
          Closed    \* every session this one hears from is in the trace

VARIABLES l,     \* the next event
          pend,  \* pend[t]: the calls thread t is inside of whose effect may be to come
          pdig,  \* pdig[i]: the digest of the i-th sample put
          gdig,  \* gdig[r]: the digest of query r
          qh     \* qh[h]: the query handle h is

traceVars == <<apiVars, l, pend, pdig, gdig, qh>>

TraceIntersects(k, s) == <<k, s>> \in Meets

Ev == Trace[l]

NoCall == [op |-> "none", e |-> "", p |-> "", k |-> "", c |-> "", d |-> "", h |-> "", done |-> TRUE]
Top(t) == IF pend[t] = <<>> THEN NoCall ELSE pend[t][Len(pend[t])]
PopPend(t) == [pend EXCEPT ![t] = SubSeq(@, 1, Len(@) - 1)]
SetDone(t) == [pend EXCEPT ![t][Len(pend[t])].done = TRUE]

Said(rc) == CASE rc = "ok" -> "OK" [] rc = "closed" -> "CLOSED" [] rc = "unknown" -> "UNKNOWN"
                 [] OTHER -> "OTHER"

LifeAside == UNCHANGED <<lifeV, untold>>
Aside == UNCHANGED <<pend, pdig, gdig, qh>>

(***************************************************************************)
(* The effect of a call, taken once between its begin and its return.      *)
(***************************************************************************)
EffectOf(t) ==
    LET f == Top(t) IN
    /\ ~f.done
    /\ CASE f.op \in {"declare", "get"} ->
              /\ Declare(t, f.e)
              /\ gdig' = IF f.op = "get" THEN [gdig EXCEPT ![f.e] = f.d] ELSE gdig
              /\ UNCHANGED <<pdig, qh>>
         [] f.op = "put" ->
              /\ WzPut(f.p, f.k, f.c) /\ LifeAside
              /\ pdig' = Append(pdig, f.d)
              /\ UNCHANGED <<gdig, qh>>
         [] f.op = "reply" ->
              /\ f.h \in Handles /\ qh[f.h] \in Queries
              /\ Data(QReply(qh[f.h])) /\ LifeAside
              /\ UNCHANGED <<pdig, gdig, qh>>
         [] f.op = "envget" ->
              /\ Elsewhere(f.e) /\ Data(Issue(f.e)) /\ LifeAside
              /\ gdig' = [gdig EXCEPT ![f.e] = f.d]
              /\ UNCHANGED <<pdig, qh>>
         [] f.op = "env" ->
              /\ Data(IF f.e \in Pubs THEN DeclarePub(f.e) ELSE DeclareTok(f.e)) /\ LifeAside
              /\ UNCHANGED <<pdig, gdig, qh>>
         [] OTHER -> FALSE

Effect(t) == EffectOf(t) /\ pend' = SetDone(t)

\* A call begins: its effect is to come. A declaration of another session's publisher or
\* token is the data's alone (env).
Begin(e, op) ==
    /\ pend' = [pend EXCEPT ![e.th] =
                  Append(@, [op |-> op, e |-> e.e, p |-> e.p, k |-> e.k, c |-> e.c,
                             d |-> e.d, h |-> e.h, done |-> FALSE])]
    /\ UNCHANGED <<apiVars, pdig, gdig, qh>>

\* A call returns: answered ok it had its effect, now if not before; answered otherwise it
\* had none, but a declaration the life refused (CLOSED).
Return(e, op) ==
    LET f == Top(e.th) IN
    /\ f.op = op /\ f.e = e.e /\ f.p = e.p /\ f.h = e.h
    /\ IF e.rc = "ok" \/ (e.rc = "closed" /\ op \in {"declare", "get"})
       THEN IF f.done
            THEN /\ op \in {"declare", "get"} => said[e.th] = Said(e.rc)
                 /\ pend' = PopPend(e.th)
                 /\ UNCHANGED <<apiVars, pdig, gdig, qh>>
            ELSE /\ EffectOf(e.th)
                 /\ op \in {"declare", "get"} => said'[e.th] = Said(e.rc)
                 /\ pend' = PopPend(e.th)
       ELSE /\ ~f.done
            /\ pend' = PopPend(e.th)
            /\ UNCHANGED <<apiVars, pdig, gdig, qh>>

(***************************************************************************)
(* The events.                                                             *)
(***************************************************************************)
Stutter == UNCHANGED <<apiVars, pend, pdig, gdig, qh>>

Callback(e) ==
    /\ CASE e.e \in Subs ->
              \E x \in Ways : \E i \in 1..Len(pending[x]) :
                  /\ pdig[pending[x][i]] = e.d
                  /\ CallSample(e.th, e.e, x, i)
                  /\ UNCHANGED qh
         [] e.e \in Queryables ->
              \E r \in Queries :
                  /\ gdig[r] = e.d /\ e.h \in Handles /\ qh[e.h] = "none"
                  /\ CallQuery(e.th, e.e, r)
                  /\ qh' = [qh EXCEPT ![e.h] = r]
         [] e.e \in Queries -> CallReply(e.th, e.e) /\ UNCHANGED qh
         [] e.e \in LSubs -> CallLiveliness(e.th, e.e, e.tk, e.kind) /\ UNCHANGED qh
         [] OTHER -> FALSE
    /\ UNCHANGED <<pend, pdig, gdig>>

\* A call that waits in the life (an undeclaration, a close) or has no effect to come (an
\* open) is still begun and returned on one thread, which the return reads.
Mark(e) == [pend EXCEPT ![e.th] = Append(@, [NoCall EXCEPT !.op = e.ev, !.e = e.e])]
Paired(e) == Top(e.th).op = e.op /\ Top(e.th).e = e.e

Own(e) ==
    CASE e.ev = "open" -> pend' = Mark(e) /\ UNCHANGED <<apiVars, pdig, gdig, qh>>
      [] e.ev = "open_ret" ->
            /\ Paired(e) /\ pend' = PopPend(e.th)
            /\ IF e.rc = "ok" THEN Data(Open) /\ LifeAside ELSE UNCHANGED apiVars
            /\ UNCHANGED <<pdig, gdig, qh>>
      [] e.ev \in {"declare", "get", "put", "reply"} -> Begin(e, e.ev)
      [] e.ev \in {"declare_ret", "get_ret", "put_ret", "reply_ret"} ->
            Return(e, e.op)
      [] e.ev = "undeclare" ->
            Undeclare(e.th, e.e) /\ pend' = Mark(e) /\ UNCHANGED <<pdig, gdig, qh>>
      [] e.ev = "undeclare_ret" ->
            /\ Paired(e) /\ pend' = PopPend(e.th) /\ UNCHANGED <<pdig, gdig, qh>>
            /\ IF L!Waiting(e.th) /\ L!Top(e.th).k = "undeclare" /\ L!Top(e.th).e = e.e
               THEN /\ ReturnWait(e.th)
                    /\ e.rc # "" => said'[e.th] = Said(e.rc)
               ELSE /\ e.rc # "" => said[e.th] = Said(e.rc)
                    /\ UNCHANGED apiVars
      [] e.ev = "close" ->
            BeginClose(e.th) /\ pend' = Mark(e) /\ UNCHANGED <<pdig, gdig, qh>>
      [] e.ev = "close_ret" ->
            /\ Paired(e) /\ pend' = PopPend(e.th) /\ UNCHANGED <<pdig, gdig, qh>>
            /\ IF L!Waiting(e.th) /\ L!Top(e.th).k = "close"
               THEN ReturnWait(e.th)
               ELSE said[e.th] = "OK" /\ UNCHANGED apiVars
      [] e.ev = "cb" -> Callback(e)
      [] e.ev = "cb_ret" ->
            /\ stack[e.th] # <<>> /\ L!Top(e.th) = L!Frame("call", e.e)
            /\ CallEnd(e.th) /\ Aside
      [] e.ev = "drop" -> Drop(e.e) /\ Aside
      [] e.ev = "final" ->
            /\ e.h \in Handles /\ qh[e.h] \in Queries
            /\ Data(QFinish(qh[e.h])) /\ LifeAside /\ Aside
      [] e.ev = "link" ->
            IF e.up
            THEN IF linked THEN Stutter ELSE Data(Reconnect) /\ LifeAside /\ Aside
            ELSE IF linked THEN WzBreak /\ LifeAside /\ Aside ELSE Stutter
      [] e.ev = "settle" -> Settle /\ LifeAside /\ Aside
      [] e.ev = "settle_void" -> Stutter
      [] OTHER -> FALSE

\* An event of another session of the process: its puts, its gets, and its publishers and
\* tokens (env_end: one its close ended), are the data's; the rest is nothing this session sees.
Other(e) ==
    CASE e.ev \in {"put", "put_ret"} /\ e.p \in Pubs ->
            IF e.ev = "put" THEN Begin(e, "put") ELSE Return(e, "put")
      [] e.ev = "declare" /\ e.e \in Pubs \cup Tokens -> Begin(e, "env")
      [] e.ev = "declare_ret" /\ e.e \in Pubs \cup Tokens -> Return(e, "env")
      [] e.ev = "get" /\ e.e \in Queries -> Begin(e, "envget")
      [] e.ev = "get_ret" /\ e.e \in Queries -> Return(e, "envget")
      [] e.ev \in {"undeclare", "env_end"} /\ e.e \in Pubs \cup Tokens ->
            IF e.e \in Pubs
            THEN IF pub[e.e] = "declared" THEN Data(UndeclarePub(e.e)) /\ LifeAside /\ Aside
                 ELSE Stutter
            ELSE IF tok[e.e] = "alive" THEN Data(UndeclareTok(e.e)) /\ LifeAside /\ Aside
                 ELSE Stutter
      [] OTHER -> Stutter

Recorded(e) == IF e.own THEN Own(e) ELSE Other(e)

(***************************************************************************)
(* The steps the trace does not record, each only when the next event      *)
(* needs it.                                                               *)
(***************************************************************************)
\* What a callback, a Final, a drop or a return of a call may need taken before it.
NeedsEffects == Ev.ev \in {"cb", "final", "drop", "settle"}

\* The queries and the network a callback of this session needs.
ForQuery == Ev.own /\ Ev.ev = "cb" /\ Ev.e \in Queryables
ForReply == Ev.own /\ Ev.ev \in {"cb", "drop"} /\ Ev.e \in Queries
ForTelling == Ev.own /\ Ev.ev = "cb" /\ Ev.e \in LSubs

HiddenData ==
    \/ ForQuery /\ \E r \in Queries :
          \/ /\ ~Closed /\ Elsewhere(r) /\ get[r] = "none"
             /\ Data(Issue(r)) /\ LifeAside
             /\ gdig' = [gdig EXCEPT ![r] = Ev.d]
             /\ UNCHANGED <<pend, pdig, qh>>
          \/ gdig[r] = Ev.d /\ Data(QArrive(r)) /\ LifeAside /\ Aside
    \/ ForReply /\
          LET g == Ev.e IN
          \/ Data(QArrive(g)) /\ LifeAside /\ Aside
          \/ Elsewhere(EnvQbl) /\ Data(DeclareQbl(EnvQbl)) /\ LifeAside /\ Aside
          \/ Data(QCall(g, EnvQbl)) /\ LifeAside /\ Aside
          \/ Ev.ev = "cb" /\ Data(QReply(g)) /\ LifeAside /\ Aside
          \/ Ev.ev = "drop" /\ Data(QFinish(g)) /\ LifeAside /\ Aside
          \/ Ev.ev = "drop" /\ \E c \in {"final", "timeout"} : GetEnd(g, c) /\ Aside
    \/ ForTelling /\
          LET tk == Ev.tk IN
          \/ /\ ~Closed /\ Elsewhere(tk)
             /\ Data(DeclareTok(tk) \/ UndeclareTok(tk)) /\ LifeAside /\ Aside
          \/ DataCatchUp(tk) /\ LifeAside /\ Aside
          \/ Telling(tk) /\ Aside
    \/ /\ Ev.ev = "put" /\ Elsewhere(Ev.p) /\ pub[Ev.p] = "none"
       /\ Data(DeclarePub(Ev.p)) /\ LifeAside /\ Aside
    \* A sample of another process, put just before it is given.
    \/ /\ ~Closed /\ Ev.own /\ Ev.ev = "cb" /\ Ev.e \in Subs
       /\ \/ Elsewhere(EnvPub) /\ pub[EnvPub] = "none"
             /\ Data(DeclarePub(EnvPub)) /\ LifeAside /\ Aside
          \/ /\ \E k \in Keys : <<k, Ev.e>> \in Meets /\ WzPut(EnvPub, k, "best_effort")
             /\ pdig' = Append(pdig, Ev.d)
             /\ LifeAside /\ UNCHANGED <<pend, gdig, qh>>

Hidden ==
    \/ NeedsEffects /\ \E t \in Threads : pend[t] # <<>> /\ Effect(t)
    \/ HiddenData

\* Register 1 holds the furthest index of the trace a behaviour reached (TraceReach).
TraceInit ==
    /\ ApiInit
    /\ l = 1
    /\ pend = [t \in Threads |-> <<>>]
    /\ pdig = <<>>
    /\ gdig = [r \in Queries |-> ""]
    /\ qh = [h \in Handles |-> "none"]
    /\ TLCSet(1, 1)

TraceNext ==
    /\ l <= Len(Trace)
    /\ \/ Recorded(Ev) /\ l' = l + 1
       \/ Hidden /\ UNCHANGED l

TraceSpec == TraceInit /\ [][TraceNext]_traceVars

\* Violated when some behaviour took every event: the trace is accepted.
TraceAccepted == l <= Len(Trace)

\* Checked as a constraint: printed each time a worker gets further than any state it saw.
TraceReach == TLCGet(1) >= l \/ (TLCSet(1, l) /\ PrintT(<<"TraceReached", l>>))

=============================================================================
