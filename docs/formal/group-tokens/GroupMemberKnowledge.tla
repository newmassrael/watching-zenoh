------------------------ MODULE GroupMemberKnowledge ------------------------
(***************************************************************************)
(* What a node of a group knows of the tokens of one other, and how it     *)
(* keeps that true (level 2 of SCE ADR 0115, D2). A design: no build holds *)
(* it whole yet.                                                           *)
(*                                                                         *)
(* The other node, the MEMBER, has one state, the tokens it declares, and  *)
(* says each change of it once, by number: its record. The ASKER holds a   *)
(* copy. A number missing in the record means the copy may be behind, so   *)
(* the asker asks and the member answers with the state it is in. What the *)
(* asker holds is one ROW:                                                 *)
(*   at      whether the member stands: none (no row), in (heard within    *)
(*           its lease), doubt (its lease ran out or the link was lost;    *)
(*           its tokens were told gone, and the row is kept)               *)
(*   state   whether the copy is right: right, to ask, waiting (for the    *)
(*           answer to its last ask), no way (it was asked, and gave no    *)
(*           whole answer)                                                 *)
(*   lines   the tokens of the copy, sure those of them the member said    *)
(*           since the copy was last in question, former those of a life   *)
(*           that may be over, told those the program was told stand       *)
(* The first is moved by what is heard of the member, and gives the second *)
(* three events and no more: a hole, the same life back, a life unknown.   *)
(*                                                                         *)
(* An ask is one datagram of two parts. The first asks for the tokens that *)
(* stand under a key the asker declares in the same datagram, which every  *)
(* node that answers tokens at all answers; the second is an Interest of   *)
(* the future alone, which a node that knows this protocol answers as well.*)
(* A Final of the second is always whole. One of the first says nothing of *)
(* whose it is: a member that ended every token and one that never says    *)
(* them to an ask send the same bytes. What tells them apart was heard     *)
(* before: the member said a token in an answer to this asker's own form   *)
(* of ask, in this life (answers). A Final of a member without that mark   *)
(* ends nothing, and its tokens end with it. A token under the id of an    *)
(* ask of another form is no mark, since a node that shares a list of key  *)
(* numbers says its tokens to one that names no key. So each token heard   *)
(* of a member without the mark is asked about, while it stands to be      *)
(* said. A whole answer ends what it left out; no other word of an answer  *)
(* ends anything.                                                          *)
(*                                                                         *)
(* An ask is made again by one beat for the member, of Beat asks. A hole   *)
(* does not set the beat back: a whole answer does, the end of the lease   *)
(* it began in, and the first word of another life.                        *)
(*                                                                         *)
(* A member of any class may be there, and no step of the asker reads the  *)
(* class: it reads what came.                                              *)
(*   both    answers both parts                                            *)
(*   pico    answers the first with its tokens, as zenoh-pico does         *)
(*   final   holds tokens and answers the first with a Final alone         *)
(*   mute    says nothing to an ask                                        *)
(*   named   as both, and says in each JOIN the number of its life and how *)
(*     often its tokens changed                                            *)
(*                                                                         *)
(* Each constant that is a part of the protocol can be switched off, and   *)
(* TLC must then find a violation.                                         *)
(*                                                                         *)
(* Taken as given:                                                         *)
(*   One path keeps its order and loses any datagram; one that comes late  *)
(*     is dropped by its number, as lost, but for a JOIN (Lates) and what  *)
(*     the life before said (Ghosts). What is lost is lost as it is said   *)
(*     here: the asker sees no difference.                                 *)
(*   The member says the next number of its channel in a JOIN, again and   *)
(*     again, and what one life said has come or is lost before the next   *)
(*     says its first word, but for what a run gives (Ghosts).             *)
(*   A node says the number of its life in every JOIN or in none, and no   *)
(*     two of its lives have the same; it counts a change with the word    *)
(*     that says it, never ahead of it (CountInStep), and a JOIN may say   *)
(*     the count of one change too few, which the next does not (Lags).    *)
(*   Of a node that says none, the first number of a new life does not     *)
(*     follow the last one heard (Alike), and a life that stands is not    *)
(*     read as another (Fars).                                             *)
(*   Fewer asks come to nothing one after another than a beat has: one is  *)
(*     lost, or its answer is, or a number missing before it spoils it.    *)
(*   A node answers each ask of one form alike, as long as it lives.       *)
(*   An answer comes whole by one address of its node.                     *)
(*   What the lease measures comes after what is on its way: the end of an *)
(*     address after all that was said, the next JOIN before the end of    *)
(*     the lines of a life in doubt.                                       *)
(*                                                                         *)
(* An ask of another node may be of a form that names no key, which a      *)
(* member of the class final answers with its tokens. No such ask bears    *)
(* the id of this asker's last one.                                        *)
(***************************************************************************)
EXTENDS Integers, Sequences

CONSTANTS
    Tokens,         \* the tokens a life may declare, each once
    Hidden,         \* those of them the key of an ask does not cover
    Classes,        \* what kinds of member there may be
    Beat,           \* the asks of one beat
    Ids,            \* the ids the asker gives its asks, one after another and round again
    TwoPaths,       \* the member stands at two addresses

    Losses,         \* the datagrams that may be lost (bounds the exploration)
    Early,          \* the windows that end while the answer is on its way (bounds it)
    Others,         \* the asks of another node, that name no key (bounds it)
    Cuts,           \* the times the link is cut (bounds it)
    Deaths,         \* the lives that end (bounds it)
    Lates,          \* the JOINs that come behind what was said after them (bounds it)
    Lags,           \* the JOINs that say the count from before the last change (bounds it)
    Fars,           \* the times a life that stands is read as another (bounds it)
    Ghosts,         \* the words of the life before that come behind this one's (bounds it)
    Alike,          \* a new life's first number follows the last one heard
    AtLeaseEnd,     \* the setting token-end-on-link-loss: a cut link tells no token gone

    FrameReturns,   \* a frame of a member in doubt brings it back, as a JOIN does
    AskNamed,       \* a Final counts for the ask whose id it says
    HoleSpoils,     \* an answer a number is missing in is not whole
    WholeKnown,     \* the first part's Final is whole only of a member that answered with tokens
    LateCounts,     \* a whole Final that comes after its window ended counts
    AsksAgain,      \* the second part is asked and answered
    CoveredOnly,    \* a whole answer ends only what its key covers
    PutAgain,       \* the same life back has its tokens told again at once
    BackAsks,       \* and is asked, unless its copy was right
    ZeroAsked,      \* a node met is asked, whatever number its JOIN says
    LateCancels,    \* a number that follows the one held takes back the end of the lines it doubted
    OlderKept,      \* and not of those a JOIN before that one doubted
    FramesProve,    \* the life a JOIN begins is proved by a frame of it, by no other JOIN
    ShownAsked,     \* a member that says a token, and none in an answer to an ask yet, is asked
    EachBeat,       \* at each such token, not at the first of its life alone
    TokensKeepBeat, \* and it does not set a beat back
    BeatEnds,       \* a member that gives no whole answer is asked no more
    HoleKeepsBeat,  \* a hole does not set the beat back
    LeaseRestarts,  \* the end of the lease a beat began in does
    LifeBeats,      \* and another life has a beat of its own
    LastOutlasts,   \* no cut shorter than the lease swallows a whole beat (GroupAskBeat)
    AddressHoles,   \* an address that ends is a hole of its member's, at once or as it comes back
    NumberKept,     \* the ids of asks go on as a row is given away
    CountAsked,     \* a count of changes past the one held is a hole, of a member that says one
    CountInStep,    \* a member counts a change as it says it, and not before
    OtherEnds,      \* another life, by the number it says, ends the lines of the one before
    BeforeKept,     \* what the life before said is dropped as it comes late
    EndsWhereMet,   \* the end of a token ends it by the address its node was met at last alone
    MarkNamed       \* a token in an answer marks its node if it names the asker's last ask

VARIABLES
    alive, class,   \* the member's life, and what it is
    fresh,          \* the tokens this life has not declared yet
    up,             \* those it declares
    raised,         \* a change is counted that is not made, and whether a JOIN said so
    answer,         \* what is left of the answer it is giving
    link,           \* the group carries datagrams
    chan,           \* what the member said that is on its way
    gap,            \* a datagram behind chan was lost
    missed,         \* one of those said a change, of a member that counts them
    other,          \* one said by its other address was
    asks,           \* the asks on their way to it
    row,            \* what the asker holds of it
    same,           \* the row is of the life the member is in
    behind,         \* the member counts a change that is not heard, ahead of chan
    unheard,        \* the asks of the beat that the cut link swallowed
    ever,           \* history: the tokens declared, by whichever life
    heard,          \* history: the tokens of this life the row was told of
    cut,            \* history: a token was told gone that stands, and was heard to
    rash,           \* history: one was, by a cut, ahead of its member's lease
    spent           \* what is used up of the bounds

vars == <<alive, class, fresh, up, raised, answer, link, chan, gap, missed, other, asks, row, same,
          behind, unheard, ever, heard, cut, rash, spent>>

Life == <<alive, class, fresh, up, raised, ever>>
Path == <<link, chan, gap, missed, other, unheard>>
Known == <<row, same, behind, heard, cut, rash>>

NoAnswer == [part |-> "none", id |-> 0, left |-> {}]

NoRow == [at |-> "none", state |-> "right", id |-> 0, lines |-> {}, sure |-> {}, told |-> {},
          former |-> {},      \* the lines of a life that may be over
          older |-> {},       \* those of them that were when the life held was doubted last
          proved |-> FALSE,   \* a frame went on from the JOIN the life held is of, or it says its
                              \* number
          short |-> FALSE,    \* the number held is one the member had passed: the next misses some
          answers |-> FALSE,  \* the mark: this life said a token in an answer, or that it is whole
          last |-> FALSE,     \* that answer ended, and may not be whole
          late |-> FALSE,     \* the member is in the life held before that JOIN
          wants |-> 0,        \* a token was said since the last Final (1), or since the ask out (2)
          once |-> FALSE,     \* one was in this life
          named |-> FALSE,    \* the JOINs of the life say its number and the count of its changes
          recent |-> {},      \* the lines said since the last of them
          kept |-> {},        \* history: the recent ones another life found
          before |-> FALSE,   \* the life held before this one is remembered
          adrift |-> FALSE,   \* its words may be coming: none is read before a JOIN
          used |-> 0,         \* the asks of the beat
          since |-> 0]        \* history: those since a whole answer, the lease's end or the life

Init == /\ alive = TRUE
        /\ class \in Classes
        /\ fresh = Tokens
        /\ up = {}
        /\ raised = "no"
        /\ answer = NoAnswer
        /\ link = TRUE
        /\ chan = <<>>
        /\ gap = FALSE
        /\ missed = FALSE
        /\ other = FALSE
        /\ asks = <<>>
        /\ row = NoRow
        /\ same = FALSE
        /\ behind = FALSE
        /\ unheard = 0
        /\ ever = {}
        /\ heard = {}
        /\ cut = FALSE
        /\ rash = FALSE
        /\ spent = [losses |-> 0, early |-> 0, others |-> 0, cuts |-> 0, deaths |-> 0, lates |-> 0,
                    fars |-> 0, ghosts |-> 0, lags |-> 0]

Spend(what) == spent' = [spent EXCEPT ![what] = @ + 1]

-----------------------------------------------------------------------------
\* The table of the row: what each event makes of it.

Hole(r) ==
    LET used == IF HoleKeepsBeat THEN r.used ELSE 0
    IN CASE r.state = "to ask" -> [r EXCEPT !.used = used]
         [] r.state = "waiting" ->
              IF HoleSpoils THEN [r EXCEPT !.state = "to ask", !.used = used] ELSE r
         [] OTHER -> [r EXCEPT !.state = "to ask", !.sure = {}, !.used = used]

Back(r) == [r EXCEPT !.at = "in",
                     !.told = IF PutAgain THEN @ \cup r.lines ELSE @,
                     !.state = IF BackAsks THEN (IF @ = "right" THEN "right" ELSE "to ask")
                               ELSE IF @ = "no way" /\ r.answers THEN "to ask" ELSE @]

\* A life the asker cannot tell is the one it knows. Read as fresh by its number alone, it would
\* not be asked (ZeroAsked). The life held stays the one before a JOIN that no frame followed.
Unknown(r, asked) == [r EXCEPT !.at = "in", !.state = IF asked THEN "to ask" ELSE "right",
                               !.sure = {}, !.former = r.lines,
                               !.older = IF r.proved THEN r.former ELSE @, !.proved = FALSE,
                               !.answers = FALSE, !.short = FALSE,
                               !.last = FALSE, !.late = FALSE, !.wants = 0, !.once = FALSE,
                               !.used = IF LifeBeats THEN 0 ELSE @,
                               !.since = IF LifeBeats THEN 0 ELSE @]

\* The number of a frame, or of a JOIN, that follows the one held, with some missing before it or
\* none. A JOIN may be one more that came late, so it proves nothing of the life it goes on.
Follows(r, missing, frame) ==
    LET known == IF r.late THEN [r EXCEPT !.proved = TRUE, !.late = FALSE, !.older = {},
                                          !.former = IF ~LateCancels THEN @
                                                     ELSE IF OlderKept THEN r.older ELSE {}]
                 ELSE [r EXCEPT !.proved = @ \/ frame \/ ~FramesProve, !.short = FALSE]
        stands == IF known.at = "doubt" THEN Back(known) ELSE known
    IN IF missing \/ r.short THEN Hole(stands) ELSE stands

Says(r, i) == [r EXCEPT !.lines = @ \cup {i}, !.sure = @ \cup {i}, !.told = @ \cup {i},
                        !.former = @ \ {i}, !.older = @ \ {i},
                        !.recent = IF r.named THEN @ \cup {i} ELSE @]

\* A Final with no token is what a member says that ended its tokens and what one says that never
\* says them to an ask. The first is known by a token in an answer, so it is asked while it has one.
Unmarked(r, i) ==
    LET said == Says(r, i)
    IN IF ~ShownAsked \/ r.answers \/ (r.once /\ ~EachBeat) THEN said
       ELSE [said EXCEPT !.state = IF @ = "waiting" THEN @ ELSE "to ask", !.wants = 1,
                         !.once = ~EachBeat, !.used = IF TokensKeepBeat THEN @ ELSE 0]

SaysIn(r, i, id) ==
    IF (id # 0 /\ id = r.id) \/ ~MarkNamed THEN Says([r EXCEPT !.answers = TRUE], i)
    ELSE Unmarked(r, i)

Ends(r, i) == [r EXCEPT !.lines = @ \ {i}, !.sure = @ \ {i}, !.told = @ \ {i},
                        !.former = @ \ {i}, !.older = @ \ {i}, !.recent = @ \ {i}]

Counts(r, id) == /\ r.state = "waiting" \/ (LateCounts /\ r.state = "no way")
                 /\ id = r.id \/ ~AskNamed

Whole(r) ==
    LET gone == (IF CoveredOnly THEN r.lines \ Hidden ELSE r.lines) \ r.sure
    IN [r EXCEPT !.lines = @ \ gone, !.told = @ \ gone, !.former = @ \ gone,
                 !.older = @ \ gone, !.state = "right", !.used = 0, !.since = 0,
                 !.last = FALSE, !.answers = TRUE, !.wants = 0,
                 !.kept = @ \ gone]

FinalOfFirst(r, id) ==
    IF ~Counts(r, id) THEN r
    ELSE IF r.answers \/ ~WholeKnown
         THEN Whole(r)
    ELSE IF r.state = "waiting"
         THEN [r EXCEPT !.last = TRUE, !.wants = IF @ = 2 THEN 0 ELSE @]
    ELSE r

FinalOfSecond(r, id) == IF Counts(r, id) THEN Whole(r) ELSE r

\* The window of the ask is over.
Over(r) == [r EXCEPT !.last = FALSE, !.wants = IF @ = 0 THEN 0 ELSE 1,
                     !.state = IF ~BeatEnds \/ (r.used < Beat /\ ~r.last) \/ r.answers
                                      \/ r.wants # 0
                               THEN "to ask" ELSE "no way"]

\* A JOIN says the number of another life than the one held: that one is over. What was said since
\* its last JOIN may be of either, and an ask that covers it will tell.
Other(r) ==
    LET unsure == (r.recent \cap r.told) \ Hidden
        stays == IF OtherEnds THEN unsure ELSE r.lines
    IN [r EXCEPT !.at = "in", !.state = "to ask", !.lines = stays, !.told = @ \cap stays,
                 !.sure = {}, !.former = {}, !.older = {}, !.proved = TRUE, !.short = FALSE,
                 !.answers = TRUE,
                 !.last = FALSE, !.late = FALSE, !.wants = 0, !.once = FALSE,
                 !.recent = {}, !.kept = unsure, !.before = TRUE, !.adrift = FALSE, !.used = 0,
                 !.since = 0]

Takes(r) == /\ row' = r
            /\ UNCHANGED rash
            /\ cut' = (cut \/ (row.told \ r.told) \cap up \cap heard # {})

-----------------------------------------------------------------------------
\* The member.

Changes(kind) == kind \in {"token", "end"}

\* What it says comes behind what is on its way, or is lost, by the address the asker counts or, of
\* a word that is no answer, by the other. A change a JOIN has counted is not counted again.
Say(kind, what, id) ==
    LET counted == class = "named" /\ Changes(kind) /\ ~(kind = "token" /\ raised = "said")
    IN /\ raised' = IF kind = "token" THEN "no" ELSE raised
       /\ \/ /\ link
             /\ chan' = Append(chan, [kind |-> kind, what |-> what, id |-> id, hole |-> gap,
                                      change |-> missed])
             /\ gap' = FALSE
             /\ missed' = FALSE
             /\ UNCHANGED <<other, spent>>
          \/ /\ ~link
             /\ gap' = TRUE
             /\ missed' = (missed \/ counted)
             /\ UNCHANGED <<chan, other, spent>>
          \/ /\ link /\ spent.losses < Losses
             /\ Spend("losses")
             /\ \/ gap' = TRUE /\ missed' = (missed \/ counted) /\ UNCHANGED other
                \/ /\ TwoPaths /\ Changes(kind)
                   /\ other' = TRUE
                   /\ UNCHANGED <<gap, missed>>
             /\ UNCHANGED chan

CountAhead ==
    /\ ~CountInStep /\ alive /\ class = "named" /\ raised = "no" /\ fresh # {}
    /\ raised' = "raised"
    /\ UNCHANGED <<alive, class, fresh, up, ever, answer, Path, asks, Known, spent>>

Declare(i) ==
    /\ alive /\ i \in fresh
    /\ CountInStep \/ class # "named" \/ raised # "no"
    /\ fresh' = fresh \ {i}
    /\ up' = up \cup {i}
    /\ ever' = ever \cup {i}
    /\ Say("token", i, 0)
    /\ UNCHANGED <<alive, class, answer, link, asks, unheard, Known>>

End(i) ==
    /\ alive /\ i \in up
    /\ up' = up \ {i}
    /\ answer' = [answer EXCEPT !.left = @ \ {i}]
    /\ Say("end", i, 0)
    /\ UNCHANGED <<alive, class, fresh, ever, link, asks, unheard, Known>>

Hear ==
    /\ alive /\ answer = NoAnswer /\ asks # <<>>
    /\ asks' = Tail(asks)
    /\ answer' = IF class = "mute" THEN NoAnswer
                 ELSE [part |-> "first", id |-> Head(asks),
                       left |-> IF class = "final" /\ Head(asks) # 0 THEN {} ELSE up \ Hidden]
    /\ UNCHANGED <<Life, Path, Known, spent>>

Answer ==
    /\ \/ \E i \in answer.left :
            /\ answer' = [answer EXCEPT !.left = @ \ {i}]
            /\ Say("answer", i, answer.id)
       \/ /\ answer.part = "first" /\ answer.left = {}
          /\ answer' = IF class = "both" /\ AsksAgain THEN [answer EXCEPT !.part = "second"]
                       ELSE NoAnswer
          /\ Say("final of first", 0, answer.id)
       \/ /\ answer.part = "second"
          /\ answer' = NoAnswer
          /\ Say("final of second", 0, answer.id)
    /\ UNCHANGED <<Life, link, asks, unheard, Known>>

Die ==
    /\ alive /\ spent.deaths < Deaths
    /\ Spend("deaths")
    /\ alive' = FALSE
    /\ up' = {}
    /\ answer' = NoAnswer
    /\ asks' = <<>>
    /\ other' = FALSE
    /\ UNCHANGED <<class, fresh, raised, ever, link, chan, gap, missed, unheard, Known>>

Restart ==
    /\ ~alive /\ chan = <<>>
    /\ alive' = TRUE
    /\ class' \in Classes
    /\ fresh' = Tokens
    /\ link' = TRUE
    /\ gap' = FALSE
    /\ missed' = FALSE
    /\ raised' = "no"
    /\ same' = FALSE
    /\ behind' = FALSE
    /\ unheard' = 0
    /\ heard' = {}
    /\ UNCHANGED <<up, ever, answer, chan, other, asks, row, cut, rash, spent>>

-----------------------------------------------------------------------------
\* The group.

Cut ==
    /\ alive /\ link /\ spent.cuts < Cuts
    /\ Spend("cuts")
    /\ link' = FALSE
    /\ gap' = (gap \/ chan # <<>>)
    /\ missed' = (missed \/ (class = "named" /\ \E i \in DOMAIN chan :
                                                  chan[i].change \/ Changes(chan[i].kind)))
    /\ chan' = <<>>
    /\ asks' = <<>>
    /\ unheard' = IF row.state = "waiting" THEN 1 ELSE 0
    /\ UNCHANGED <<Life, answer, other, Known>>

\* A cut that swallowed a whole beat was longer than the lease: the member is in doubt first.
Heal ==
    /\ ~link
    /\ ~LastOutlasts \/ row.at # "in" \/ unheard < Beat
    /\ link' = TRUE
    /\ unheard' = 0
    /\ UNCHANGED <<Life, answer, chan, gap, missed, other, asks, Known, spent>>

OtherAsks ==
    /\ alive /\ link /\ spent.others < Others
    /\ Spend("others")
    /\ asks' = Append(asks, 0)
    /\ UNCHANGED <<Life, answer, Path, Known>>

-----------------------------------------------------------------------------
\* The asker.

Front == Head(chan)

Made(r) == CASE Front.kind = "token" -> Unmarked(r, Front.what)
             [] Front.kind = "answer" -> SaysIn(r, Front.what, Front.id)
             [] Front.kind = "end" -> Ends(r, Front.what)
             [] Front.kind = "final of first" -> FinalOfFirst(r, Front.id)
             [] OTHER -> FinalOfSecond(r, Front.id)

\* A member that stood at two addresses comes back with a number missing, whatever was heard: what
\* it said by the other in the silence is not known.
Missing(hole) == hole \/ (AddressHoles /\ TwoPaths /\ row.at = "doubt")

HeardNow == IF Front.kind \in {"token", "answer"} THEN heard \cup {Front.what} ELSE heard

\* A word of a member whose JOINs count its changes. A number missing before it is no hole yet: the
\* next JOIN says whether a change was in it. But an answer may be missing what was.
ReadCounted ==
    IF BeforeKept /\ row.before /\ (Front.hole \/ row.adrift)
    THEN /\ row' = [row EXCEPT !.adrift = TRUE]
         /\ behind' = (behind \/ Front.change \/ Changes(Front.kind))
         /\ UNCHANGED <<other, same, heard, cut, rash>>
    ELSE LET stands == IF row.at = "doubt" THEN Back(row) ELSE row
         IN /\ Takes(Made(IF Missing(FALSE) \/ (Front.hole /\ stands.state = "waiting")
                          THEN Hole(stands) ELSE stands))
            /\ behind' = (behind \/ Front.change)
            /\ heard' = HeardNow
            /\ other' = (other /\ row.at # "doubt")
            /\ UNCHANGED same

ReadPlain ==
    /\ IF row.at = "none" \/ (~same /\ ~Alike)
       THEN UNCHANGED <<Known, other>>  \* of a node not met, or its number is not near the one held
       ELSE IF row.at = "doubt" /\ ~FrameReturns
       THEN same' = TRUE /\ UNCHANGED <<row, other, behind, heard, cut, rash>>
       ELSE /\ other' = (other /\ row.at # "doubt")
            /\ Takes(Made(Follows(row, Missing(Front.hole), TRUE)))
            /\ same' = TRUE
            /\ heard' = HeardNow
            /\ UNCHANGED behind

Read ==
    /\ chan # <<>>
    /\ chan' = Tail(chan)
    /\ IF row.named /\ (same \/ Alike) THEN ReadCounted ELSE ReadPlain
    /\ UNCHANGED <<Life, answer, link, gap, missed, asks, unheard, spent>>

Asked == IF ZeroAsked THEN {TRUE} ELSE BOOLEAN

\* What a JOIN that says no number of its life makes of a row that has none either.
JoinPlain ==
    /\ class # "named" /\ ~row.named
    /\ behind' = FALSE
    /\ UNCHANGED raised
    /\ \/ /\ same \/ (Alike /\ row.at # "none")
          /\ Takes(Follows(row, Missing(gap /\ chan = <<>>), FALSE))
          /\ other' = (other /\ row.at # "doubt")
          /\ UNCHANGED spent
       \/ /\ ~same /\ (~Alike \/ row.at = "none")
          /\ \E asked \in Asked : Takes(Unknown(row, asked))
          /\ UNCHANGED <<other, spent>>
       \/ /\ same /\ spent.fars < Fars
          /\ Spend("fars")
          /\ \E asked \in Asked : Takes(Unknown(row, asked))
          /\ UNCHANGED other

\* What one that says it makes of a row that has one. The count is that of the changes said before
\* the JOIN, and one past the count held is a hole, whatever else was lost. One that says too few is
\* a hole at the next.
JoinCounted ==
    /\ class = "named" /\ row.named
    /\ IF same
       THEN \E lags \in BOOLEAN :
            LET stands == IF row.at = "doubt" THEN Back(row) ELSE row
                owed == behind \/ (missed /\ chan = <<>>)
                changed == (owed \/ raised = "raised") /\ ~lags
                lost == (gap /\ chan = <<>>) \/ row.adrift
                hole == (CountAsked /\ changed) \/ Missing(FALSE)
                           \/ (lost /\ stands.state = "waiting")
            IN /\ lags => owed /\ spent.lags < Lags
               /\ IF lags THEN Spend("lags") ELSE UNCHANGED spent
               /\ behind' = lags
               /\ Takes([(IF hole THEN Hole(stands) ELSE stands) EXCEPT
                            !.adrift = FALSE, !.recent = {}])
               /\ raised' = IF raised = "raised" /\ ~lags THEN "said" ELSE raised
               /\ other' = (other /\ row.at # "doubt")
       ELSE /\ Takes(Other(row))
            /\ behind' = FALSE
            /\ UNCHANGED <<raised, other, spent>>

\* A node says the number of its life in every JOIN of it or in none, so where only the row or only
\* the JOIN has one it is another life; which lines are its is not known.
JoinOther ==
    /\ (class = "named") # row.named
    /\ behind' = FALSE
    /\ Takes([Unknown([row EXCEPT !.proved = @ \/ class = "named"], TRUE) EXCEPT
                 !.named = (class = "named"), !.answers = (class = "named"),
                 !.proved = (class = "named"), !.recent = {}, !.kept = {}, !.before = FALSE,
                 !.adrift = FALSE])
    /\ UNCHANGED <<raised, other, spent>>

\* A JOIN may come between any two datagrams. One behind the last says what is missing at the end.
ReadJoin ==
    /\ alive /\ link
    /\ gap' = (gap /\ chan # <<>>)
    /\ missed' = (missed /\ chan # <<>>)
    /\ same' = TRUE
    /\ JoinPlain \/ JoinCounted \/ JoinOther
    /\ UNCHANGED <<alive, class, fresh, up, ever, answer, link, chan, asks, unheard, heard>>

\* A JOIN the member said before much else comes behind it, and is read as another life's where it
\* says no number of its own. A second may have been said between the first and what came ahead of
\* both: by the number of the first it goes on.
LateJoin ==
    /\ alive /\ same /\ ~row.named /\ row.at = "in" /\ spent.lates < Lates
    /\ Spend("lates")
    /\ \/ LET late == row.proved \/ row.late
          IN Takes([Unknown(row, TRUE) EXCEPT !.late = late, !.short = ~late])
       \/ /\ row.late
          /\ LET held == IF FramesProve THEN row
                         ELSE [row EXCEPT !.proved = TRUE, !.late = FALSE, !.short = TRUE]
             IN Takes(held) \/ Takes(Hole(held))
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard>>

\* What the life before said comes behind the first JOIN of this one: a JOIN, or the end of a token.
\* The asker holds the numbers of both. No number says of a word that is not the next of this life
\* which of the two it is of, so it waits for a JOIN.
BehindItsLife ==
    /\ alive /\ same /\ row.named /\ row.before /\ spent.ghosts < Ghosts
    /\ Spend("ghosts")
    /\ \/ IF BeforeKept THEN UNCHANGED <<row, same, cut, rash>>
          ELSE Takes(Other(row)) /\ same' = FALSE
       \/ /\ \E i \in Tokens :
                IF BeforeKept THEN row' = [row EXCEPT !.adrift = TRUE] /\ UNCHANGED <<cut, rash>>
                ELSE Takes(Ends(IF row.state = "waiting" THEN Hole(row) ELSE row, i))
          /\ UNCHANGED same
    /\ UNCHANGED <<Life, answer, Path, asks, behind, heard>>

\* The end of a token the life before said comes late, by an address this one was not met at last.
\* The asker cannot tell it from one of this life, so it asks.
EndElsewhere ==
    /\ TwoPaths /\ alive /\ same /\ ~row.named /\ row.at = "in"
    /\ spent.deaths > 0 /\ spent.ghosts < Ghosts
    /\ Spend("ghosts")
    /\ \E i \in Tokens : Takes(IF EndsWhereMet THEN Hole(row) ELSE Ends(row, i))
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard>>

\* The lease of one address of the member runs out while another stands. Of a member in doubt none
\* does: all of them have.
AddressEnd ==
    /\ other /\ row.at # "doubt" /\ chan = <<>>
    /\ other' = FALSE
    /\ Takes(IF AddressHoles /\ row.at = "in" THEN Hole(row) ELSE row)
    /\ UNCHANGED <<Life, answer, link, chan, gap, missed, asks, unheard, same, behind, heard,
                   spent>>

Ask ==
    /\ row.at = "in" /\ row.state = "to ask" /\ row.used < Beat
    /\ LET id == (row.id % Ids) + 1
       IN /\ Takes([row EXCEPT !.state = "waiting", !.id = id, !.sure = {},
                               !.last = FALSE, !.wants = IF @ = 0 THEN 0 ELSE 2,
                               !.used = @ + 1, !.since = @ + 1])
          /\ \/ /\ alive /\ link
                /\ asks' = Append(asks, id)
                /\ UNCHANGED spent
             \/ /\ alive /\ link /\ spent.losses < Losses
                /\ Spend("losses")
                /\ UNCHANGED asks
             \/ /\ ~alive \/ ~link
                /\ UNCHANGED <<asks, spent>>
    /\ unheard' = IF link \/ unheard = Beat THEN unheard ELSE unheard + 1
    /\ UNCHANGED <<Life, answer, link, chan, gap, missed, other, same, behind, heard>>

\* Nothing of either is on its way to the other.
Still == chan = <<>> /\ asks = <<>> /\ answer = NoAnswer

WindowOver ==
    /\ row.at = "in" /\ row.state = "waiting" /\ Still
    /\ Takes(Over(row))
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard, spent>>

WindowOverEarly ==
    /\ row.at = "in" /\ row.state = "waiting" /\ ~Still /\ spent.early < Early
    /\ Spend("early")
    /\ Takes(Over(row))
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard>>

\* The lease the beat began in is over: no ask of it is left to make. A token it had none left for
\* begins another.
BeatOver ==
    /\ LeaseRestarts /\ row.used > 0
    /\ row.state \in {"right", "no way"} \/ (row.state = "to ask" /\ row.used >= Beat)
    /\ Takes([row EXCEPT !.used = 0, !.since = 0, !.wants = 0,
                         !.state = IF row.wants # 0 THEN "to ask" ELSE @])
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard, spent>>

\* The lease of a life that may be over ends its lines that no word stood by since. Of a member that
\* is sure to answer whole, its answer does.
FormerEnd ==
    /\ row.former # {} /\ ~row.late /\ ~row.named
    /\ Takes([row EXCEPT !.lines = @ \ row.former, !.sure = @ \ row.former,
                         !.told = @ \ row.former, !.former = {}, !.older = {}])
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard, spent>>

\* The member's lease runs out: its tokens are told gone, and the row is kept.
Suspect ==
    /\ row.at = "in" /\ chan = <<>> /\ (~alive \/ ~link)
    /\ row' = [row EXCEPT !.at = "doubt", !.told = {}]
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard, cut, rash, spent>>

\* Under the other value of the setting the asker's own link, lost, does so at once.
LinkEnds ==
    /\ ~AtLeaseEnd /\ row.at = "in" /\ alive /\ ~link
    /\ row' = [row EXCEPT !.at = "doubt", !.told = {}]
    /\ rash' = (rash \/ row.told \cap up \cap heard # {})
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard, cut, spent>>

\* The store gives the row to another node.
GiveAway ==
    /\ row.at = "doubt"
    /\ row' = [NoRow EXCEPT !.id = IF NumberKept THEN row.id ELSE 0]
    /\ same' = FALSE
    /\ behind' = FALSE
    /\ heard' = {}
    /\ UNCHANGED <<Life, answer, Path, asks, cut, rash, spent>>

-----------------------------------------------------------------------------
Next == \/ \E i \in Tokens : Declare(i) \/ End(i)
        \/ Hear \/ Answer \/ Die \/ Restart
        \/ Cut \/ Heal \/ OtherAsks
        \/ CountAhead \/ BehindItsLife \/ EndElsewhere
        \/ Read \/ ReadJoin \/ LateJoin \/ AddressEnd
        \/ Ask \/ WindowOver \/ WindowOverEarly \/ BeatOver \/ FormerEnd \/ Suspect
        \/ LinkEnds \/ GiveAway

Spec == Init /\ [][Next]_vars

\* What a node does as it hears and what a lease does happen. What a program does, a loss, a cut, a
\* death and the store's need of a row need not.
LiveSpec == /\ Spec
            /\ WF_vars(Hear) /\ WF_vars(Answer) /\ WF_vars(Read) /\ WF_vars(ReadJoin)
            /\ WF_vars(Heal) /\ WF_vars(AddressEnd) /\ WF_vars(Ask) /\ WF_vars(WindowOver)
            /\ WF_vars(BeatOver) /\ WF_vars(FormerEnd) /\ WF_vars(Suspect)
            /\ WF_vars(LinkEnds)

-----------------------------------------------------------------------------
\* No token is told gone while its member stands and declares it, once it was heard to.
NoneCut == ~cut

\* None is told gone for a cut that its member's lease outlasts.
NoneRash == ~rash

\* A member heard again has every token the row holds of its life told, with no answer waited for.
BackAtOnce == row.at = "in" => (row.lines \ row.former) \subseteq row.told

\* A member that says the number of its life has no token of the life before told, once a JOIN of it
\* was read, but those said since the last JOIN of that life, which an ask will tell.
NoneOfBefore ==
    row.named /\ same /\ row.at = "in" => row.told \subseteq heard \cup row.kept \cup row.former

\* A member is asked no more than a beat's asks without a whole answer or a lease between.
RestsApart == row.since <= Beat

\* The tokens a member that can be asked declares are told, and of any other those heard of.
Returns ==
    <>[]((IF class \in {"both", "pico", "named"} THEN up \ Hidden ELSE up \cap heard)
            \subseteq row.told)

\* What ended is told gone: of a member that knows both parts, or is known to say its tokens in an
\* answer, each token; of any other those of a life that is over.
Buried ==
    <>[](row.told \subseteq
           (IF ~alive THEN {}
            ELSE IF class \in {"both", "named"} \/ (class = "pico" /\ row.answers)
            THEN up \cup (Hidden \ fresh)
            ELSE Tokens \ fresh))

\* And a node of zenoh-pico comes to be known so, while it has a token an ask covers.
Shown == <>[](class = "pico" /\ up \ Hidden # {} => row.answers)

\* Nothing is asked for ever, whatever the member says to an ask.
Rests == <>[](row.at = "in" => row.state \in {"right", "no way"})

-----------------------------------------------------------------------------
Service == INSTANCE GroupTokenService WITH
    live <- up \cap heard,
    held <- row.told,
    doubt <- (row.at = "doubt")

Refines == Service!Spec

=============================================================================
