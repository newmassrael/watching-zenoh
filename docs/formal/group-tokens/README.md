# TLA+ models of what a node of a group knows of the others' tokens

Status: design, 2026-12-31, the day the owner approved the structure. No build holds the whole of it
yet, and each step of the code waits for its part here. TLC has not run these modules yet:
what a run is to find is written in its configuration, and no state count is recorded.

A node of a group hears what the others say and is told by nobody that it missed a word. It has to
answer three questions of each other node, and the design keeps one table for each: does it stand, is
it the life known before, and does what it said still hold. The models here are of the places where those
tables meet something they do not decide: the member itself, the time its asks take, the nodes that
hear an ask meant for another, and a store with fewer rows than nodes. One member can be modelled
alone because no cell of its table reads another member; what the others do to it is that its row may
be given away while it is in doubt, and that their asks are answered too.

This directory has its own manifest, judged by `sce-codegen formal models` (SCE ADR 0146) as the
others of `docs/formal` are.

## 1. Files

| File | What it is |
|------|------------|
| `GroupTokenService.tla` | The promise: a token told alive was declared, and one that stands is told gone only as its whole node comes to be doubted. |
| `GroupMemberKnowledge.tla` | One member and the row held of it: its lives, the copy of its tokens, the asks and their beat. `Refines` checks it against the promise. Its head says what it takes as given. |
| `MemberChart.tla`, `MemberChartFlat.tla`, `MemberChartAssumptions.tla` | The chart of a member, `sources/session/proposed/group_member.scxml`, as SCE writes its model; `scripts/formal/regen-transport-models.sh` writes them, never a hand. The code is generated of the same document. |
| `MemberChart.cfg`, `_without_entry_order`, `_below_queue_cutoff` | The chart keeps SCXML's order and its queue holds what it raises. |
| `GroupMemberAsChart.tla` | Joins the two: at each step of `GroupMemberKnowledge` the chart is given the events of it, and must come to the same row. |
| `GroupMemberKnowledge.cfg`, `_cut`, `_hidden` | What is never to happen, under a loss, a cut, a life that ends, and a token no ask covers. |
| `GroupMemberKnowledge_live*.cfg` | What is to happen in the end, one bound opened at a time; one without the fairness, which violates. |
| `GroupMemberKnowledge_alike.cfg`, `_far.cfg`, `_asks_all_lost.cfg` | Violate: the bounds of what is kept (section 3). |
| `GroupMemberKnowledge_at_once.cfg`, `_live_at_once.cfg` | The other value of the setting `token-end-on-link-loss`: what it gives up, and that all else holds. |
| `GroupAskBeat.tla` | When the asks of one member are made, in ticks, and how soon its copy is right. |
| `GroupAskBeat_last_*.cfg`, `_sooner.cfg`, `_short_beat.cfg` | Violate: the times are the least that do. |
| `GroupAskHarm.tla` | The asks, beside a node of zenoh-pico and two that share a list of key numbers, one of which answers nothing. |
| `GroupAskHarm_number_in_a_list.cfg` | Violates: the promise of the deployment the form of the ask stands on. |
| `GroupRowService.tla` | The promise of the store: an ample table that may forget a node in doubt. |
| `GroupRowStore.tla` | Two rows for three nodes. `Refines` checks it against that promise. |
| `*_without_*.cfg` | One part taken out each; the tables below. |
| `models.json` | The manifest, in the format of SCE's `schemas/sce-formal-models.v1.schema.json`. |

## 2. What each part keeps

Of one member (`GroupMemberKnowledge`):

| Part | What it keeps | Without it TLC is to find |
|------|---------------|---------------------------|
| `FrameReturns` | a frame of a member in doubt is as good a proof of it as a JOIN | the token it said missing for good, since its number was moved on (`Returns`) |
| `AskNamed` | a Final counts for the ask whose id it says | a token said ahead of the last ask told gone (`NoneCut`) |
| `HoleSpoils` | an answer a datagram is missing in ends nothing | the token that was in it told gone (`NoneCut`) |
| `WholeKnown` | the Final of a member that never answered with a token ends nothing | the token of a member that ends an ask and says none told gone (`NoneCut`) |
| `LateCounts` | a whole Final that comes after its window still counts, as long as no hole and no other ask came between | a token whose end was lost told for good (`Buried`) |
| `AsksAgain` | the second part, whose Final is always whole | the same, of a member that never said a token in an answer (`Buried`) |
| `CoveredOnly` | a whole answer ends only what its key covers | a token of another key told gone (`NoneCut`) |
| `PutAgain` | a member back from doubt has its tokens told at once | one the row holds and does not tell (`BackAtOnce`) |
| `BackAsks` | and is asked, unless its copy was right | a token missing for good whose every ask the cut link swallowed (`Returns`) |
| `ZeroAsked` | a node met is asked, whatever its number | a token it said before missing for good (`Returns`) |
| `LateCancels` | a number that follows the one held takes back the doubt of a late JOIN | a token told gone that stands (`NoneCut`) |
| `OlderKept` | but not the end of the lines of a life before that one | a line of a dead life held as one of the member that is back (`BackAtOnce`) |
| `BeatEnds` | a member that gives no whole answer is asked no more | asks without end (`Rests`) |
| `HoleKeepsBeat` | a hole does not set the beat back | more asks than a beat has within its lease (`RestsApart`) |
| `LeaseRestarts` | the end of its lease does | a member never asked again, its beat used up before the token was declared (`Returns`) |
| `LifeBeats` | and another life has a beat of its own | a new life left with the one ask the dead one did not use, and that lost (`Returns`) |
| `LastOutlasts` | the last ask of a beat comes a lease or more after the first | a whole beat swallowed by a cut that no lease noticed (`Returns`) |
| `AddressHoles` | an address that ends while another stands is a hole, and so is the return of a member that stood at two | the token said by it missing for good (`Returns`) |
| `NumberKept` | the ids of asks are the session's, not the row's | the Final of an old answer taken for that of a new ask (`NoneCut`) |

The classes of member are what the nodes met in the field do: `both` is one of this design; `pico` one
of zenoh-pico, and one of an earlier wz, which answers alike; `final` a node that shares a list of key
numbers and ends an ask with a Final alone, whatever tokens it holds; `mute` one that shares such a list
and says nothing to an ask.

Of the chart (`GroupMemberAsChart`): the model above is written by hand and the code is generated of the
chart, so a promise of the one says something of the other only as far as they take the same steps. Each
step is a function of the row and of what is read, and `AsTheChart` compares them at every row reached:
where it holds, the chart keeps what `GroupMemberKnowledge` keeps at the same constants. Each part of
that table is taken out of the model alone, and the two must then differ. Between them the runs pass
every pair of a leaf and an event that can come about but `node.left`, which no member here says.

Of the time (`GroupAskBeat`): the four asks of a beat come 0, 1, 3 and 9 eighths of the lease after the
first. An answer that was swallowed by a cut may have been followed by a word of the member within the
window of the first ask, an eighth of the lease; so a last ask at 7 or at 8 eighths can be lost to the
same cut before the member is doubted, and at 9 cannot. After five eighths of a lease with nothing
lost the copy is right.

Of the asks (`GroupAskHarm`):

| Part | What it keeps | Without it TLC is to find |
|------|---------------|---------------------------|
| `Numbered` | an ask names its key by a number declared beside it, whoever was met | a node not met yet silenced (`Harmless`) |
| `GetNumbered` | so does that of a program's get | a node silenced (`Harmless`) |
| `Undeclared` | the datagram of an ask takes the number back behind it | the number written down in a node of zenoh-pico, once more for each ask (`NothingKept`) |
| `NoReplay` | a subscription says its ask no second time as the link is back | a node silenced (`Harmless`) |
| `AskBack` | a hole and the link come back are asked for | a token missing for good (`ReturnsHarmlessly`) |
| `OwnTime` | the ask of a member ends by time, whatever the others said | asks without end beside a node that says nothing to one (`Rests`) |

Of the store (`GroupRowStore`):

| Part | What it keeps | Without it TLC is to find |
|------|---------------|---------------------------|
| `Standing` | the row of a node that stands is given to nobody | it given away (`StandingKept`) |
| `InOrder` | a free row first, then one past its time, then one still kept | one still kept given beside a free one (`KeptLast`) |
| `Drops` | a row given away takes nothing along | a node that holds another's tokens (`Refines`) |

## 3. What the protocol cannot keep

- **The same life.** Nothing on the wire says which life a node is in, so the asker reads it from the
  distance of two numbers. A new life whose first number follows the last one heard is taken for the
  old one (`Alike`), and one that stands and is heard after very many numbers for a new one
  (`Fars`). Each has a run that shows the harm. A number of the life in the JOIN, as the
  `instance_id` of NORM (RFC 5740, section 4.2.1), would take both away.
- **A death told from a silence.** A cut longer than the lease tells the tokens of a node that stands
  gone, and they are told again as it is heard. No shorter one does, unless the setting says that the
  loss of the link is told at once (`NoneRash`).
- **Every ask lost.** A member that says nothing to an ask looks like one whose answers are all lost,
  and the asks of the first must end. So a member that never answered with tokens, and of which each
  ask of a beat came to nothing, stays as it is until a number of it is missing again
  (`_asks_all_lost`). One loss may spoil two asks: the answer it took, and the next, which shows it.
- **A lost end of a member that never said a token in an answer.** Its Final is the one a node that
  hides its tokens gives. A member that knows the second part is told apart by it; of any other the
  token stands until that life ends, and `Buried` says no more than that of it.
- **The number of the ask in a list.** `Harmless` stands on no node of the group holding it.

## 4. How the models are bounded

A step of loss, of a cut, of a death and the like is used up after the count its configuration gives.
Numbers are only compared, so a word says whether one is missing before it and no more. A datagram is
lost as it is said, since the asker sees no difference. Only `GroupAskBeat` has a clock. In the others a
step that waits for a window, a lease or a beat may come at any moment the times allow, and what the
times allow is stated in the head of each module. What holds here holds at the sizes the configurations
give; the walks of the code and its recorded runs are for the rest.
