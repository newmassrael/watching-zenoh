# TLA+ model of what shows that a member names keys by the list

Status: 2026-12-31. The code follows it (`crates/wz-session-core/src/peer_list.rs`). The
counts in `models.json` are those of the same search written outside TLC; TLC has to find the same.

A session that holds a list of key numbers hears a member of its group that says no list name a key by a
number of it. The member may hold the list and never announce it, or be a node of zenoh-pico that gave a
key of its own that number, whose declaration was lost. Read by the list, a value of the second is handed
on under another key. The model is of when the first can be told from the second.

This directory has its own manifest, judged by `sce-codegen formal models` (SCE ADR 0146) as the
others of `docs/formal` are.

## 1. The rule

A value named so on the reliable channel is read by the list where nothing was missed on that channel
from the node's first message up to it, or from an ask for the keys the node numbers, through the end of
its answer, up to it. That value and all after it are read, on either channel and past any loss, until
the node declares a number or takes one back, which ends it for the node's life. Every other value is
counted and handed to nobody.

## 2. Files

| File | What it is |
|------|------------|
| `ListNodeEvidence.tla` | One node of either kind, its two channels, what is lost of them, and the session. Its head says what is read of zenoh-pico, why the rule does, and what is taken as given. |
| `ListNodeEvidence.cfg`, `_two_threads` | The rule, beside a node that puts from one thread and from two. The node numbers its own keys: one of the list is handed no value under another's key, whatever is read. |
| `ListNodeEvidence_reads.cfg` | Violates, as the witness that a node of the list met late is read, past a hole too. |
| `ListNodeEvidence_before.cfg`, `_aside`, `_foreign_id` | Violate: one part taken out each (section 3). |
| `ListNodeEvidence_overlap*.cfg` | A program that breaks the rule of the API (section 4). |
| `models.json` | The manifest, in the format of SCE's `schemas/sce-formal-models.v1.schema.json`. |

## 3. What each part keeps

| Part | What it keeps | Without it TLC is to find |
|------|---------------|---------------------------|
| `Before` = FALSE | a value named ahead of the ask shows nothing | a key let go of before the answer, whose end is said behind it |
| `ReadsAside` = FALSE | a best effort value shows nothing, and is read only once a reliable one has shown the list | a declaration lost on the reliable channel, which no best effort value reveals |
| `UniqueAsk` | the end of an answer counts for an ask no other node makes by that id | the end of an answer to another node's ask, which names no key |

## 4. What is not kept

A program that undeclares a key while another thread of it is in a put by that key may have the put leave
behind the answer (`_overlap`). zenoh-pico takes the handle from its caller, so no program that keeps to
its API does. A second value asked for covers one putting thread (`_overlap_two`) and not two; a second
answer covers neither. The code asks for one value.

## 5. What the bounds leave out

Runs of more than three reliable messages or one best effort one on their way at once, of more than two
asks that wait for the node at once, of more than two keys it has at once, and of another node's ask by an
id this session gives only later. How many messages, asks and numbers a run has is not bounded.

## 6. Not modelled

A group whose `group-key-form` is `shared`: there the deployment states that a declaration that was lost
need not have been sent, so the numbers of such a member are read until it declares one of its own, on
that word and on no rule of this model. How the ask is written and when it is made. A node that counts
its numbers on a channel for each priority, whose numbers are read on no evidence at all.
