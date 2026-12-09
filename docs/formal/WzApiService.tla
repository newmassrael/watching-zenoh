------------------------------- MODULE WzApiService -------------------------------
(***************************************************************************)
(* What a program written to wz's C API may rely on: every clause of       *)
(* PicoApiService, and one clause wz promises past it. Its promise         *)
(* (WzRefines) is composed as SCE composes a timed module's                *)
(* (W3CTest388Timed, TimedRefines): the refinement of ApiService it        *)
(* extends from PicoApiService (Refines), and its own clause beside it.    *)
(* That every behaviour of it is one of PicoApiService is checked as well  *)
(* (RefinesPico).                                                          *)
(*                                                                         *)
(* DELIVERED. A reliable sample put with congestion control BLOCK reaches  *)
(* every subscriber whose key expression intersects its key and that was   *)
(* known when it was put, within the lease, while the links hold. A        *)
(* subscriber is KNOWN once a settle has passed since it was declared and  *)
(* the link has held since: the settle (Settle) is the environment's step  *)
(* that says a lease has passed with every link holding, so the            *)
(* declaration has reached every session and every sample in flight on a   *)
(* timely link has arrived. No settle passes while such a sample is owed   *)
(* (DeliveredBySettle): its publisher's session sends it whether or not    *)
(* the subscriber's session answered the Interest it was asked.            *)
(*                                                                         *)
(* zenoh-pico 1.10.2 does not promise it: a publisher's session that was    *)
(* not answered the Interest it asked a peer drops the sample there. The   *)
(* preset's promise is PicoApiService alone, and a run of zenoh-pico is    *)
(* read against it; a run of wz is read against this module. The           *)
(* difference is the intended difference row of the preset parity record, *)
(* docs/upstream-parity.md, section 5a.2 (DELIVERED), which names this     *)
(* module.                                                                 *)
(*                                                                         *)
(* Taken as given, beside those of PicoApiService:                         *)
(*   TimelyLink, read for samples: a link that holds delivers within the   *)
(*     lease, so a settle does not pass while a sample is in flight on it. *)
(*     A configuration that takes it out finds a settle that passed with a *)
(*     sample owed.                                                        *)
(***************************************************************************)
EXTENDS PicoApiService

VARIABLES known,  \* known[s]: a settle passed since s was declared, the link holding since
          owed,   \* <<s, id>>: sample id, reliable and BLOCK, owed to the known subscriber s
          short   \* history: a settle passed while a sample was owed

wzV == <<known, owed, short>>
allVars == <<vars, wzV>>

Owed(s) == {o \in owed : o[1] = s}

WzInit == /\ Init
          /\ known = [s \in Subs |-> FALSE]
          /\ owed = {}
          /\ short = FALSE

\* A sample put while the link holds is owed to every known subscriber it is in flight to.
WzPut(p, k, c) ==
    /\ Put(p, k, c)
    /\ owed' = owed \cup
         IF c = "reliable_block" /\ linked
         THEN {<<s, Len(puts) + 1>> : s \in {s \in Subs : known[s] /\ sub[s] = "declared"
                                                         /\ Intersects(k, s)}}
         ELSE {}
    /\ UNCHANGED <<known, short>>

\* A delivery pays the sample it gives and those before it on its way, which it loses.
WzDeliver(x, i) ==
    /\ Deliver(x, i)
    /\ owed' = owed \ {<<x[1], pending[x][j]>> : j \in 1..i}
    /\ UNCHANGED <<known, short>>

\* A link lost may lose every sample in flight; a subscriber is known again only after the
\* next settle.
WzBreak == /\ Break
           /\ known' = [s \in Subs |-> FALSE]
           /\ owed' = {}
           /\ UNCHANGED short

WzUndeclareSub(s) == /\ UndeclareSub(s)
                     /\ known' = [known EXCEPT ![s] = FALSE]
                     /\ owed' = owed \ Owed(s)
                     /\ UNCHANGED short

WzClose == /\ Close
           /\ known' = [s \in Subs |-> FALSE]
           /\ owed' = {}
           /\ UNCHANGED short

\* A lease passes with the link holding: under TimelyLink nothing is owed by then.
Settle == /\ session = "open" /\ linked
          /\ TimelyLink => owed = {}
          /\ short' = (short \/ owed # {})
          /\ known' = [s \in Subs |-> sub[s] = "declared"]
          /\ UNCHANGED <<owed, vars>>

\* Every other step of PicoApiService, leaving wz's variables as they are.
Kept == /\ \/ Open \/ Reconnect
           \/ \E p \in Pubs : DeclarePub(p) \/ UndeclarePub(p)
           \/ \E s \in Subs : DeclareSub(s)
           \/ \E q \in Queryables : DeclareQbl(q) \/ UndeclareQbl(q)
           \/ \E r \in Queries :
                 \/ Issue(r) \/ QArrive(r) \/ QRefuse(r) \/ QReply(r) \/ QFinish(r)
                 \/ Receive(r) \/ EndAtFinal(r) \/ Timeout(r)
                 \/ \E q \in Queryables : QCall(r, q)
           \/ \E t \in Tokens : DeclareTok(t) \/ UndeclareTok(t) \/ Appear(t) \/ Vanish(t)
           \/ \E l \in LSubs : DeclareLSub(l) \/ UndeclareLSub(l)
        /\ UNCHANGED wzV

WzNext == \/ Kept \/ WzClose \/ WzBreak \/ Settle
          \/ \E p \in Pubs, k \in Keys, c \in Classes : WzPut(p, k, c)
          \/ \E s \in Subs : WzUndeclareSub(s)
          \/ \E x \in Ways : \E i \in 1..Len(pending[x]) : WzDeliver(x, i)

WzSpec == WzInit /\ [][WzNext]_allVars

\* Every behaviour of this module is one of PicoApiService: checked as a property.
RefinesPico == Spec

\* No settle passed while a reliable BLOCK sample was owed to a known subscriber.
DeliveredBySettle == ~short

\* wz's promise: ApiService, kept as PicoApiService keeps it, and DELIVERED.
WzRefines == Refines /\ []DeliveredBySettle

(***************************************************************************)
(* Mutants. Each is a step that a configuration which must fail puts in    *)
(* place of one of this module's (TLC's "<-"), declared there "against"    *)
(* it; no step here reads one.                                             *)
(***************************************************************************)
\* For Settle: a settle that loses what is in flight on a link that holds, which only the link's
\* loss does in PicoApiService.
SettleLosing ==
    /\ session = "open" /\ linked
    /\ TimelyLink => owed = {}
    /\ short' = (short \/ owed # {})
    /\ known' = [s \in Subs |-> sub[s] = "declared"]
    /\ pending' = [x \in Ways |-> <<>>]
    /\ UNCHANGED <<owed, session, linked, late, pub, sub, puts, got, gap, queryV, livV>>

=============================================================================
