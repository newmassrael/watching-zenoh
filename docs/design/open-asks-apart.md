# What an open asks, apart from what its session reads

A session's config used to be one value (`CoopConfig`): the open read it, and the engine kept the
whole of it for as long as the session lived. Fifteen of its fields are read by the open alone. The
engine held them anyway: the bytes were the session's for its life, a later reader could take an
open's answer for the session's own, and what a program handed for the open (a credential, a judge)
had to be taken out of the kept value by hand, one field at a time.

## 1. The structure

Two types with no field in common (`crates/wz-capi-coop/src/engine.rs`):

- `CoopConfig`: what the engine reads while its session lives. The engine keeps it whole, in the
  place the open wrote it.
- `OpenAsks`: what the open alone reads. It is a field of the open's input (`OpenInput::asks`) and
  the engine has no place for it.

The prepare of an open reads `OpenAsks`, makes each value into what the session holds of it, and
drops it in place at its end, before the engine is built. The last step names every field in one
pattern without `..`, so a field added to the type is made into something there or the build does
not compile. This is the ownership form of a known rule: a value whose life is one phase belongs to
that phase, and a later phase that cannot name it cannot misuse it.

Two shapes were weighed and left. One config with a reduced copy for the engine states the list of
fields twice and moves the config once more. A config that nests the open's part keeps all of it in
the engine, which is the state this ends.

## 2. The fields

| Field of `OpenAsks` | What the prepare makes of it |
|---|---|
| `zid`, `owned_address` | the session's zid, in its transport |
| `endpoints` (their count), `dial_set` | the plan's rows, and what a dial after the open goes beside |
| `usrpwd`, `pubkey`, `handshake_offer` | moved into the transport, which builds each link's dispatch |
| `sample_judge` | moved into the engine's own place for it, read with no lock held |
| `namespace` | moved into the session's keys, no longer copied |
| `node_clock`, `clock_moves` | the node's clock, and the watch the engine is woken from |
| `interfaces` | the links' bounds on interfaces, two numbers of what the process's runtime lends; a build with access rules on groups keeps them |
| `compression`, `max_links`, `scout_answer` | the handshake's offer, the multilink key, the scout answerer's socket |

## 3. What stays as it was

The codes and the order of refusals, the order the open draws its entropy in, every default, and
every public name of the C ABIs. An open refused after its prepare is built and then dropped, as
before, so the fields the prepare writes are let go of by the engine's one drop.

## 4. Memory

The engine's config is smaller by these fields and the open's input is larger by them. A build whose
links lend their buffers lays the input in the session's first buffer, which is zeroed once the open
is done. A build that lends none holds it in the frame of the open.

An input too long for that buffer would send the whole room, the config and the limits with it, back
into a frame of every open, and say nothing. So what the C ABI's open holds there is held to one batch
when the build is compiled (`OpenRoom::MOST`), and the engine prepared takes the bytes of what it was
prepared from, which is over by then.

## 5. The claims and what holds each

| Claim | Held by |
|---|---|
| Nothing reads an open's answer after the open | the type: the engine has no such field |
| No field of the asks is left unread | the pattern without `..` at the end of the prepare |
| A refused open and a closed session let go of what they were handed once | `tests::sample_verdict::what_an_open_asks_is_let_go_of_once_however_it_ends` |
| No behaviour is added, so a build that leaves a feature out pays nothing | the images, measured at the end of the replacement |
