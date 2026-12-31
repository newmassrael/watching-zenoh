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
\* tokens may be the whole of it.
\* @type: Set({again: Bool, alone: Bool, ours: Bool, rest: Bool});
Ends == {e \in [ours : BOOLEAN, again : BOOLEAN, rest : BOOLEAN, alone : BOOLEAN] :
            ~(e.again /\ e.rest) /\ (e.alone => e.rest)}

\* @type: Set({far: Bool, life: Str, was: Str});
Readings == [life : Verdicts, was : VerdictsBefore, far : BOOLEAN]

\* @type: Set($event);
GivenEvents ==
    {Variant(tag, UNIT) :
        tag \in {"Ev_ask_2edue", "Ev_beat_2eover", "Ev_former_2eover", "Ev_node_2ehole",
                 "Ev_node_2eleft", "Ev_node_2esilent", "Ev_row_2etaken", "Ev_tokens_2eheard",
                 "Ev_window_2eover"}}
    \cup {Variant("Ev_node_2ejoin", r) : r \in Readings}
    \cup {Variant("Ev_node_2eframe", r) : r \in Readings}
    \cup {Variant("Ev_word_2etoken", [ours |-> ours, heard |-> heard]) :
             ours \in BOOLEAN, heard \in BOOLEAN}
    \cup {Variant("Ev_word_2eend", [here |-> here]) : here \in BOOLEAN}
    \cup {Variant("Ev_answer_2eend", e) : e \in Ends}

=============================================================================
