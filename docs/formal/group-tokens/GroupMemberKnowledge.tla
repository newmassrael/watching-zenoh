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
(* A Final of the second is always whole. One of the first is whole only   *)
(* of a member that said a token in an answer of this life, since a node   *)
(* that shares a list of key numbers ends the ask and says none of its     *)
(* tokens. A whole answer ends what it left out; no other word of an       *)
(* answer ends anything.                                                   *)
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
(*                                                                         *)
(* Each constant that is a part of the protocol can be switched off, and   *)
(* TLC must then find a violation.                                         *)
(*                                                                         *)
(* Taken as given:                                                         *)
(*   One path keeps its order and loses any datagram; one that comes late  *)
(*     is dropped by its number, as lost, but for a JOIN (Lates). What is  *)
(*     lost is lost as it is said here: the asker sees no difference.      *)
(*   The member says the next number of its channel in a JOIN, again and   *)
(*     again, and what one life said has come or is lost before the next   *)
(*     says its first word.                                                *)
(*   The first number of a new life does not follow the last one heard     *)
(*     (Alike), and a life that stands is not read as another (Fars).      *)
(*   Fewer asks come to nothing one after another than a beat has: one is  *)
(*     lost, or its answer is, or a number missing before it spoils it.    *)
(*   A node answers each ask of one form alike, as long as it lives.       *)
(*   An answer comes whole by one address of its node.                     *)
(*   What the lease measures comes after what is on its way: the end of an *)
(*     address after all that was said, the next JOIN before the end of    *)
(*     the lines of a life in doubt.                                       *)
(*                                                                         *)
(* An ask of another node is one for every token as well; its answer says  *)
(* tokens, and its Final ends nothing here, as one of any other number.    *)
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
    Others,         \* the asks of another node (bounds it)
    Cuts,           \* the times the link is cut (bounds it)
    Deaths,         \* the lives that end (bounds it)
    Lates,          \* the JOINs that come behind what was said after them (bounds it)
    Fars,           \* the times a life that stands is read as another (bounds it)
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
    BeatEnds,       \* a member that gives no whole answer is asked no more
    HoleKeepsBeat,  \* a hole does not set the beat back
    LeaseRestarts,  \* the end of the lease a beat began in does
    LifeBeats,      \* and another life has a beat of its own
    LastOutlasts,   \* no cut shorter than the lease swallows a whole beat (GroupAskBeat)
    AddressHoles,   \* an address that ends is a hole of its member's, at once or as it comes back
    NumberKept      \* the ids of asks go on as a row is given away

VARIABLES
    alive, class,   \* the member's life, and what it is
    fresh,          \* the tokens this life has not declared yet
    up,             \* those it declares
    answer,         \* what is left of the answer it is giving
    link,           \* the group carries datagrams
    chan,           \* what the member said that is on its way
    gap,            \* a datagram behind chan was lost
    other,          \* one said by its other address was
    asks,           \* the asks on their way to it
    row,            \* what the asker holds of it
    same,           \* the row is of the life the member is in
    unheard,        \* the asks of the beat that the cut link swallowed
    ever,           \* history: the tokens declared, by whichever life
    heard,          \* history: the tokens of this life the row was told of
    cut,            \* history: a token was told gone that stands, and was heard to
    rash,           \* history: one was, by a cut, ahead of its member's lease
    spent           \* what is used up of the bounds

vars == <<alive, class, fresh, up, answer, link, chan, gap, other, asks, row, same, unheard, ever,
          heard, cut, rash, spent>>

Life == <<alive, class, fresh, up, ever>>
Path == <<link, chan, gap, other, unheard>>
Known == <<row, same, heard, cut, rash>>

NoAnswer == [part |-> "none", id |-> 0, left |-> {}]

NoRow == [at |-> "none", state |-> "right", id |-> 0, lines |-> {}, sure |-> {}, told |-> {},
          former |-> {},      \* the lines of a life that may be over
          older |-> {},       \* those of them that were when the life held was doubted last
          proved |-> FALSE,   \* something followed the JOIN the life held is of
          answers |-> FALSE,  \* the member said a token in an answer of this life, and ended it
          spoke |-> FALSE,    \* it said one in the answer waited for
          last |-> FALSE,     \* that answer ended, and may not be whole
          late |-> FALSE,     \* the member is in the life held before that JOIN
          used |-> 0,         \* the asks of the beat
          since |-> 0]        \* history: those since a whole answer, the lease's end or the life

Init == /\ alive = TRUE
        /\ class \in Classes
        /\ fresh = Tokens
        /\ up = {}
        /\ answer = NoAnswer
        /\ link = TRUE
        /\ chan = <<>>
        /\ gap = FALSE
        /\ other = FALSE
        /\ asks = <<>>
        /\ row = NoRow
        /\ same = FALSE
        /\ unheard = 0
        /\ ever = {}
        /\ heard = {}
        /\ cut = FALSE
        /\ rash = FALSE
        /\ spent = [losses |-> 0, early |-> 0, others |-> 0, cuts |-> 0, deaths |-> 0, lates |-> 0,
                    fars |-> 0]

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
\* not be asked (ZeroAsked). The life held stays the one before a JOIN that nothing followed.
Unknown(r, asked) == [r EXCEPT !.at = "in", !.state = IF asked THEN "to ask" ELSE "right",
                               !.sure = {}, !.former = r.lines,
                               !.older = IF r.proved THEN r.former ELSE @, !.proved = FALSE,
                               !.answers = FALSE, !.spoke = FALSE,
                               !.last = FALSE, !.late = FALSE,
                               !.used = IF LifeBeats THEN 0 ELSE @,
                               !.since = IF LifeBeats THEN 0 ELSE @]

\* A number that follows the one held, with some missing before it or none.
Follows(r, missing) ==
    LET known == IF r.late THEN [r EXCEPT !.proved = TRUE, !.late = FALSE, !.older = {},
                                          !.former = IF ~LateCancels THEN @
                                                     ELSE IF OlderKept THEN r.older ELSE {}]
                 ELSE [r EXCEPT !.proved = TRUE]
        stands == IF known.at = "doubt" THEN Back(known) ELSE known
    IN IF missing THEN Hole(stands) ELSE stands

Says(r, i) == [r EXCEPT !.lines = @ \cup {i}, !.sure = @ \cup {i}, !.told = @ \cup {i},
                        !.former = @ \ {i}, !.older = @ \ {i}]

SaysIn(r, i, id) == Says([r EXCEPT !.spoke = @ \/ (r.state = "waiting" /\ id = r.id)], i)

Ends(r, i) == [r EXCEPT !.lines = @ \ {i}, !.sure = @ \ {i}, !.told = @ \ {i},
                        !.former = @ \ {i}, !.older = @ \ {i}]

Counts(r, id) == /\ r.state = "waiting" \/ (LateCounts /\ r.state = "no way")
                 /\ id = r.id \/ ~AskNamed

Whole(r) ==
    LET gone == (IF CoveredOnly THEN r.lines \ Hidden ELSE r.lines) \ r.sure
    IN [r EXCEPT !.lines = @ \ gone, !.told = @ \ gone, !.former = @ \ gone,
                 !.older = @ \ gone, !.state = "right", !.used = 0, !.since = 0,
                 !.last = FALSE, !.spoke = FALSE]

FinalOfFirst(r, id) ==
    IF ~Counts(r, id) THEN r
    ELSE IF r.answers \/ r.spoke \/ ~WholeKnown
         THEN [Whole(r) EXCEPT !.answers = r.answers \/ r.spoke]
    ELSE IF r.state = "waiting" THEN [r EXCEPT !.last = TRUE] ELSE r

FinalOfSecond(r, id) == IF Counts(r, id) THEN Whole(r) ELSE r

\* The window of the ask is over.
Over(r) == [r EXCEPT !.last = FALSE,
                     !.spoke = LateCounts /\ @,
                     !.state = IF ~BeatEnds \/ (r.used < Beat /\ ~r.last) \/ r.answers
                               THEN "to ask" ELSE "no way"]

Takes(r) == /\ row' = r
            /\ UNCHANGED rash
            /\ cut' = (cut \/ (row.told \ r.told) \cap up \cap heard # {})

-----------------------------------------------------------------------------
\* The member.

\* What it says comes behind what is on its way, or is lost, by the address the asker counts or, of
\* a word that is no answer, by the other.
Say(kind, what, id) ==
    \/ /\ link
       /\ chan' = Append(chan, [kind |-> kind, what |-> what, id |-> id, hole |-> gap])
       /\ gap' = FALSE
       /\ UNCHANGED <<other, spent>>
    \/ /\ ~link
       /\ gap' = TRUE
       /\ UNCHANGED <<chan, other, spent>>
    \/ /\ link /\ spent.losses < Losses
       /\ Spend("losses")
       /\ \/ gap' = TRUE /\ UNCHANGED other
          \/ TwoPaths /\ kind \in {"token", "end"} /\ other' = TRUE /\ UNCHANGED gap
       /\ UNCHANGED chan

Declare(i) ==
    /\ alive /\ i \in fresh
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
                       left |-> IF class = "final" THEN {} ELSE up \ Hidden]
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
    /\ UNCHANGED <<class, fresh, ever, link, chan, gap, unheard, Known>>

Restart ==
    /\ ~alive /\ chan = <<>>
    /\ alive' = TRUE
    /\ class' \in Classes
    /\ fresh' = Tokens
    /\ link' = TRUE
    /\ gap' = FALSE
    /\ same' = FALSE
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
    /\ UNCHANGED <<Life, answer, chan, gap, other, asks, Known, spent>>

OtherAsks ==
    /\ alive /\ link /\ spent.others < Others
    /\ Spend("others")
    /\ asks' = Append(asks, 0)
    /\ UNCHANGED <<Life, answer, Path, Known>>

-----------------------------------------------------------------------------
\* The asker.

Front == Head(chan)

Made(r) == CASE Front.kind = "token" -> Says(r, Front.what)
             [] Front.kind = "answer" -> SaysIn(r, Front.what, Front.id)
             [] Front.kind = "end" -> Ends(r, Front.what)
             [] Front.kind = "final of first" -> FinalOfFirst(r, Front.id)
             [] OTHER -> FinalOfSecond(r, Front.id)

\* A member that stood at two addresses comes back with a number missing, whatever was heard: what
\* it said by the other in the silence is not known.
Missing(hole) == hole \/ (AddressHoles /\ TwoPaths /\ row.at = "doubt")

Read ==
    /\ chan # <<>>
    /\ chan' = Tail(chan)
    /\ other' = (other /\ row.at # "doubt")
    /\ IF row.at = "none" \/ (~same /\ ~Alike)
       THEN UNCHANGED Known  \* of a node it has not met, or whose number is not near the one held
       ELSE IF row.at = "doubt" /\ ~FrameReturns
       THEN same' = TRUE /\ UNCHANGED <<row, heard, cut, rash>>
       ELSE /\ Takes(Made(Follows(row, Missing(Front.hole))))
            /\ same' = TRUE
            /\ heard' = IF Front.kind \in {"token", "answer"} THEN heard \cup {Front.what}
                        ELSE heard
    /\ UNCHANGED <<Life, answer, link, gap, asks, unheard, spent>>

Asked == IF ZeroAsked THEN {TRUE} ELSE BOOLEAN

\* A JOIN may come between any two datagrams. One behind the last says what is missing at the end.
ReadJoin ==
    /\ alive /\ link
    /\ gap' = (gap /\ chan # <<>>)
    /\ same' = TRUE
    /\ \/ /\ same \/ (Alike /\ row.at # "none")
          /\ Takes(Follows(row, Missing(gap /\ chan = <<>>)))
          /\ other' = (other /\ row.at # "doubt")
          /\ UNCHANGED spent
       \/ /\ ~same /\ (~Alike \/ row.at = "none")
          /\ \E asked \in Asked : Takes(Unknown(row, asked))
          /\ UNCHANGED <<other, spent>>
       \/ /\ same /\ spent.fars < Fars
          /\ Spend("fars")
          /\ \E asked \in Asked : Takes(Unknown(row, asked))
          /\ UNCHANGED other
    /\ UNCHANGED <<Life, answer, link, chan, asks, unheard, heard>>

\* A JOIN the member said before much else comes behind it, and is read as another life's.
LateJoin ==
    /\ alive /\ same /\ row.at = "in" /\ spent.lates < Lates
    /\ Spend("lates")
    /\ Takes([Unknown(row, TRUE) EXCEPT !.late = row.proved \/ row.late])
    /\ UNCHANGED <<Life, answer, Path, asks, same, heard>>

\* The lease of one address of the member runs out while another stands. Of a member in doubt none
\* does: all of them have.
AddressEnd ==
    /\ other /\ row.at # "doubt" /\ chan = <<>>
    /\ other' = FALSE
    /\ Takes(IF AddressHoles /\ row.at = "in" THEN Hole(row) ELSE row)
    /\ UNCHANGED <<Life, answer, link, chan, gap, asks, unheard, same, heard, spent>>

Ask ==
    /\ row.at = "in" /\ row.state = "to ask" /\ row.used < Beat
    /\ LET id == (row.id % Ids) + 1
       IN /\ Takes([row EXCEPT !.state = "waiting", !.id = id, !.sure = {}, !.spoke = FALSE,
                               !.last = FALSE, !.used = @ + 1, !.since = @ + 1])
          /\ \/ /\ alive /\ link
                /\ asks' = Append(asks, id)
                /\ UNCHANGED spent
             \/ /\ alive /\ link /\ spent.losses < Losses
                /\ Spend("losses")
                /\ UNCHANGED asks
             \/ /\ ~alive \/ ~link
                /\ UNCHANGED <<asks, spent>>
    /\ unheard' = IF link \/ unheard = Beat THEN unheard ELSE unheard + 1
    /\ UNCHANGED <<Life, answer, link, chan, gap, other, same, heard>>

\* Nothing of either is on its way to the other.
Still == chan = <<>> /\ asks = <<>> /\ answer = NoAnswer

WindowOver ==
    /\ row.at = "in" /\ row.state = "waiting" /\ Still
    /\ Takes(Over(row))
    /\ UNCHANGED <<Life, answer, Path, asks, same, heard, spent>>

WindowOverEarly ==
    /\ row.at = "in" /\ row.state = "waiting" /\ ~Still /\ spent.early < Early
    /\ Spend("early")
    /\ Takes(Over(row))
    /\ UNCHANGED <<Life, answer, Path, asks, same, heard>>

\* The lease the beat began in is over: no ask of it is left to make.
BeatOver ==
    /\ LeaseRestarts /\ row.used > 0
    /\ row.state \in {"right", "no way"} \/ (row.state = "to ask" /\ row.used >= Beat)
    /\ Takes([row EXCEPT !.used = 0, !.since = 0])
    /\ UNCHANGED <<Life, answer, Path, asks, same, heard, spent>>

\* The lease of a life that may be over ends its lines that no word stood by since.
FormerEnd ==
    /\ row.former # {} /\ ~row.late
    /\ Takes([row EXCEPT !.lines = @ \ row.former, !.sure = @ \ row.former,
                         !.told = @ \ row.former, !.former = {}, !.older = {}])
    /\ UNCHANGED <<Life, answer, Path, asks, same, heard, spent>>

\* The member's lease runs out: its tokens are told gone, and the row is kept.
Suspect ==
    /\ row.at = "in" /\ chan = <<>> /\ (~alive \/ ~link)
    /\ row' = [row EXCEPT !.at = "doubt", !.told = {}]
    /\ UNCHANGED <<Life, answer, Path, asks, same, heard, cut, rash, spent>>

\* Under the other value of the setting the asker's own link, lost, does so at once.
LinkEnds ==
    /\ ~AtLeaseEnd /\ row.at = "in" /\ alive /\ ~link
    /\ row' = [row EXCEPT !.at = "doubt", !.told = {}]
    /\ rash' = (rash \/ row.told \cap up \cap heard # {})
    /\ UNCHANGED <<Life, answer, Path, asks, same, heard, cut, spent>>

\* The store gives the row to another node.
GiveAway ==
    /\ row.at = "doubt"
    /\ row' = [NoRow EXCEPT !.id = IF NumberKept THEN row.id ELSE 0]
    /\ same' = FALSE
    /\ heard' = {}
    /\ UNCHANGED <<Life, answer, Path, asks, cut, rash, spent>>

-----------------------------------------------------------------------------
Next == \/ \E i \in Tokens : Declare(i) \/ End(i)
        \/ Hear \/ Answer \/ Die \/ Restart
        \/ Cut \/ Heal \/ OtherAsks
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

\* A member is asked no more than a beat's asks without a whole answer or a lease between.
RestsApart == row.since <= Beat

\* The tokens a member that can be asked declares are told, and of any other those heard of.
Returns ==
    <>[]((IF class \in {"both", "pico"} THEN up \ Hidden ELSE up \cap heard) \subseteq row.told)

\* What ended is told gone: of a member that knows both parts each token, of any other those of
\* a life that is over.
Buried ==
    <>[](row.told \subseteq
           (IF ~alive THEN {}
            ELSE IF class = "both" THEN up \cup (Hidden \ fresh)
            ELSE Tokens \ fresh))

\* Nothing is asked for ever, whatever the member says to an ask.
Rests == <>[](row.at = "in" => row.state \in {"right", "no way"})

-----------------------------------------------------------------------------
Service == INSTANCE GroupTokenService WITH
    live <- up \cap heard,
    held <- row.told,
    doubt <- (row.at = "doubt")

Refines == Service!Spec

=============================================================================
