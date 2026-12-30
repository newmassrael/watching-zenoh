# TLA+ model of the tag of a datagram link

Status: design, 2026-12-31. The policy `datagram-close-tag` turns the protocol on; it is off by default.

A Close of zenoh is two bytes, its header and its reason, and says nothing of whose it is. Over a
stream it can only be the stream's. Over a datagram link it is read by whoever holds the address: one
the network kept back, or carries twice, ends the next session between the same two addresses. Both
upstreams read it so. Those are the same addresses only where the node that dials binds its port
(`#bind=`), since another port is chosen for each dial otherwise.

The protocol is the Verification Tag of SCTP (RFC 9260, sections 3.3.2, 8.5 and 8.5.1), with one tag for
both ways: the node that dials draws 32 bits anew for each try, and the four messages of the handshake
and each Close carry them between two ends that know the tag.

This directory has its own manifest, judged by `sce-codegen formal models` (SCE ADR 0146) as the
others of `docs/formal` are.

## 1. Files

| File | What it is |
|------|------------|
| `LinkTag.tla` | The protocol: a node that dials, one try after another, the links its listener makes of them, and a network that keeps every message. Its head says what it keeps and what it takes as given. |
| `LinkTag.cfg` | Both ends know the tag, and the listener opens a link by that link's cookie alone. |
| `LinkTag_any_cookie.cfg`, `LinkTag_first_unaware_any_cookie.cfg` | The listener opens for an OpenSyn whatever cookie it echoes, and answers no tag. |
| `LinkTag_first_unaware.cfg`, `LinkTag_second_unaware.cfg`, `LinkTag_listener_unaware.cfg` | One end, or one of the tries, knows no tag. |
| `LinkTag_half_is_let_go.cfg`, `LinkTag_any_cookie_as_off.cfg` | Violate: the bounds of what is kept (section 3). |
| `LinkTag_without_*.cfg` | One part taken out each; the table below. |
| `models.json` | The manifest, in the format of SCE's `schemas/sce-formal-models.v1.schema.json`. |

## 2. What each part keeps

| Part | What it keeps | Without it TLC is to find |
|------|---------------|---------------------------|
| `Tags` | a session is ended by its own Close | the session of the second try ended by the Close of the first (`SessionKept`) |
| `Refuses` | a peer known to carry the tag is heard by it alone | the Close of a try that knew no tag ending the next one's session (`ConfirmedKept`) |
| `LearnsFirst` | a peer that knows no tag is heard as before | the Close of such a listener passed over (`OwnHeard`) |
| `JudgesAnswer` | a try is answered by the answer to it | the second try linked to the first one's link, and ended by the Close of the other (`SessionKept`) |
| `OpenCarries` | the listener learns of its peer by the message that opens the link | the link of a try that knew the tag opened by one that knows none, whose Close it passes over (`OwnHeard`) |
| `BindsFirst` | the peer a listener answers a tag is the one whose OpenSyn opens the link | the link of a try that knows the tag opened by the OpenSyn of one that knew none, whose Close that try passes over (`OwnHeard`) |

## 3. What is not kept

- The Close of a try given up before it heard an answer carries no tag, since it is not known yet
  whether the peer reads one. Brought late, it lets a later try's half-open link go, and that try is
  made again; it ends no session that is up between two ends that know the tag.
- A listener that takes an OpenSyn whatever cookie it echoes (`handshake-cookie` = `fixed` or
  `unchecked`, whose cookie is no link's own) cannot tell that of a try that knew no tag from its
  link's own, so it never learns that its peer carries the tag. It answers none, and its links are kept
  as with the policy off: a late Close ends a later session, and no end passes over its own peer's.

## 4. A peer that does not know the extension

The tag is an extension that is not mandatory (`establishment_ext_id::LINK_TAG`). The one message a peer
that does not know it is ever sent it in is the InitSyn of a node that turned the policy on: such a peer
answers with no tag, and nothing after carries one. Read in the sources; no peer below ends the link or
the session for it:

| Peer | What it does with the entry on an InitSyn |
|------|-------------------------------------------|
| zenoh 1.10.2 | reads past it: `extension::skip` refuses a mandatory one alone (`commons/zenoh-codec/src/common/extension.rs` @ `if u.is_mandatory() {`) |
| zenoh-pico 1.10.2 | reads past it: `_z_init_decode_ext` refuses a mandatory one alone (`vendor/zenoh-pico/src/protocol/codec/transport.c` @ `} else if (_Z_MSG_EXT_IS_MANDATORY(extension->_header)) {`), and its InitAck carries its own patch level and echoes nothing |
| wz without the tag, or with the policy off | reads past it (`crates/wz-session-core/src/ext_admit.rs`), and answers with none |
| a node whose list of key ids is fixed when it is built | reads past it: it refuses a mandatory entry alone, and the digest of its list is another extension beside this one |

Were a peer to end the attempt for it all the same, the open would fail and no session would be cut
short; the policy is a node's own, and off it writes the InitSyn it always wrote.

## 5. Not modelled

The four messages' repeats that begin nothing (an InitSyn said again is answered by the same
InitAck). The time a half-open link or a silent peer is given. The other messages of a link: a Frame is
judged by its sequence number and a KeepAlive says only that something lives at the address, so one of
another session may hold a link until its lease as it did. A tag guessed by a third party.
