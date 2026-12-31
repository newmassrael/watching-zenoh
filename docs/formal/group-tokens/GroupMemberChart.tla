-------------------------- MODULE GroupMemberChart --------------------------
(***************************************************************************)
(* The chart of a group's member, MemberChart, with each event the engine  *)
(* may give it and the data that event carries. A manifest names an event  *)
(* from outside and says nothing of its data, and the conditions of this   *)
(* chart read them, so the set is written here (GivenEvents).              *)
(***************************************************************************)
EXTENDS MemberChart

\* What the numbers of a JOIN or of a frame say of the life held:
\* sources/algorithms/member_life_verdict.scxml.
\* @type: Set(Str);
Verdicts == {"same", "same_missed", "unknown", "same_skipped", "other", "before",
             "unknown_named"}

\* What they say of the life held before the last JOIN, of a node that says the number of none.
\* @type: Set(Str);
VerdictsBefore == {"same", "same_missed", "unknown"}

\* The end of an answer is of one part of the ask, and that for what a node declares beside its
\* tokens may be the whole of it. One of a subscriber's ask is of the first part, and none of ours.
\* @type: Set({again: Bool, alone: Bool, held: Bool, ours: Bool, rest: Bool});
Ends == {e \in [ours : BOOLEAN, again : BOOLEAN, rest : BOOLEAN, alone : BOOLEAN,
                held : BOOLEAN] :
            /\ ~(e.again /\ e.rest)
            /\ e.alone => e.rest
            /\ e.held => ~(e.ours \/ e.again \/ e.rest)}

\* @type: Set({far: Bool, life: Str, was: Str});
Readings == [life : Verdicts, was : VerdictsBefore, far : BOOLEAN]

\* A JOIN a life begins with says that nothing was said before it.
\* @type: Set({awaited: Bool, begins: Bool, far: Bool, first: Bool, life: Str, stood: Bool, was: Str});
Joins == {j \in [life : Verdicts, was : VerdictsBefore, far : BOOLEAN, first : BOOLEAN,
                 begins : BOOLEAN, stood : BOOLEAN, awaited : BOOLEAN] : j.begins => j.first}

\* A token in an answer to an ask of this session is in an answer.
\* @type: Set({asked: Bool, here: Bool, ours: Bool});
Words == {t \in [ours : BOOLEAN, asked : BOOLEAN, here : BOOLEAN] : t.ours => t.asked}

\* @type: Set($event);
GivenEvents ==
    {Variant(tag, UNIT) :
        tag \in {"Ev_ask_2edue", "Ev_beat_2eover", "Ev_former_2eover", "Ev_node_2ehole",
                 "Ev_node_2eleft", "Ev_node_2esilent", "Ev_row_2etaken", "Ev_window_2eover",
                 "Ev_word_2eunread"}}
    \cup {Variant("Ev_node_2ejoin", j) : j \in Joins}
    \cup {Variant("Ev_node_2eframe", r) : r \in Readings}
    \cup {Variant("Ev_word_2etoken", t) : t \in Words}
    \cup {Variant("Ev_tokens_2eheard", [stand |-> stand]) : stand \in BOOLEAN}
    \cup {Variant("Ev_address_2eover", [here |-> here]) : here \in BOOLEAN}
    \cup {Variant("Ev_word_2eend", [here |-> here]) : here \in BOOLEAN}
    \cup {Variant("Ev_answer_2eend", e) : e \in Ends}

=============================================================================
