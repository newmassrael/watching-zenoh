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
             "unknown_again", "unknown_named"}

\* What they say of the life held before the last JOIN: each verdict a condition compares it with,
\* and one that stands for the rest, which no condition tells apart.
\* @type: Set(Str);
VerdictsBefore == {"same", "same_missed", "unknown", "other"}

\* @type: Set({far: Bool, life: Str, was: Str});
Readings == [life : Verdicts, was : VerdictsBefore, far : BOOLEAN]

\* @type: Set($event);
GivenEvents ==
    {Variant(tag, UNIT) :
        tag \in {"Ev_ask_2edue", "Ev_beat_2eover", "Ev_former_2eover", "Ev_node_2ehole",
                 "Ev_node_2eleft", "Ev_node_2esilent", "Ev_row_2etaken", "Ev_window_2eover"}}
    \cup {Variant("Ev_node_2ejoin", r) : r \in Readings}
    \cup {Variant("Ev_node_2eframe", r) : r \in Readings}
    \cup {Variant("Ev_word_2etoken", [ours |-> ours]) : ours \in BOOLEAN}
    \cup {Variant("Ev_word_2eend", [here |-> here]) : here \in BOOLEAN}
    \cup {Variant("Ev_answer_2eend", [ours |-> ours, again |-> again]) :
             ours \in BOOLEAN, again \in BOOLEAN}

=============================================================================
