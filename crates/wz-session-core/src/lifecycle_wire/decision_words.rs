// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The words of the decision record (decision D24 of `docs/session-lifecycle-intent.md`): one
//! table, written once for both profiles and every reader, of how a decision of the reference
//! monitor is said. A fixed node's ring and a heap node's log write each decision as the same line
//! of `key=value` words, so a reader of either reads one vocabulary.
//!
//! The words are this table's own and not the `Debug` spelling of the enums they name, which
//! changes whenever an enum does. Each word is lower snake case, so a line splits on its spaces.
//!
//! A line is, in this order, with the fields in brackets written only when the record has them:
//!
//! ```text
//! made=<n> subject=<who> verb=<verb> [peer=<zid>] [generation=<n>] channel=<channel> decision=<permit|deny> reason=<reason> [digest=<hex>] [key=<key>]
//! ```
//!
//! `made` is the decision's sequence number in the record it was written to, so a reader counts
//! the rows it missed (Common Criteria FAU_STG.4). A zid is spelled as a key spells it. The digest
//! of a written value is the first sixteen bytes a row keeps of its SHA-256 (decision D22), two
//! lowercase hex digits a byte in order, so a row of fixed size names what was written. The key is
//! last and runs to the end of the line, since a key expression's text has no bound; a record of
//! fixed size keeps no key and writes none.

use core::fmt;

use crate::lifecycle_monitor::{Channel, Decided, Decision, Grounds, Refusal, Subject};
use crate::lifecycle_node::{Verb, Zid};
use crate::lifecycle_wire::{CLOSE_VERB, OPEN_VERB, RESET_VERB, STATUS_VERB};
use crate::text_out::TextOut;

/// The verb of a write of the node's configuration, as the decision record says it.
pub const CONFIGURE_VERB: &str = "configure";

/// The word of `verb`: the word its key carries, and `configure` for a write of the node's
/// configuration.
pub const fn verb_word(verb: Verb) -> &'static str {
    match verb {
        Verb::Open => OPEN_VERB,
        Verb::Close => CLOSE_VERB,
        Verb::Reset => RESET_VERB,
        Verb::Status => STATUS_VERB,
        Verb::Configure => CONFIGURE_VERB,
    }
}

/// The word of the channel a request came over.
pub const fn channel_word(channel: Channel) -> &'static str {
    match channel {
        Channel::Pipe => "pipe",
        Channel::Query => "query",
        Channel::Push => "push",
        Channel::AdminWrite => "admin_write",
    }
}

/// The word of why a request was permitted.
pub const fn grounds_word(grounds: Grounds) -> &'static str {
    match grounds {
        Grounds::PipeOwner => "pipe_owner",
        Grounds::Granted => "granted",
        Grounds::GrantedForKey => "granted_for_key",
        Grounds::GrantedToAnyone => "granted_to_anyone",
    }
}

/// The word of why a request was refused.
pub const fn refusal_word(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::NotBound => "not_bound",
        Refusal::PipeNotPermitted => "pipe_not_permitted",
        Refusal::Unproven => "unproven",
        Refusal::NotListed => "not_listed",
        Refusal::OutsideGrant => "outside_grant",
        Refusal::NotFresh => "not_fresh",
    }
}

/// The `decision` word: `permit` or `deny`.
pub const fn decision_word(decision: Decision) -> &'static str {
    match decision {
        Decision::Permit(_) => "permit",
        Decision::Deny(_) => "deny",
    }
}

/// The `reason` word: the grounds of a permit or the refusal of a denial.
pub const fn reason_word(decision: Decision) -> &'static str {
    match decision {
        Decision::Permit(grounds) => grounds_word(grounds),
        Decision::Deny(refusal) => refusal_word(refusal),
    }
}

/// The word of a subject that proves no zid, or the prefix of the zid of one that does.
const fn subject_head(subject: &Subject) -> &'static str {
    match subject {
        Subject::Pipe => "pipe",
        Subject::Verified(_) => "link:",
        Subject::Sealed(_) => "sealed:",
        Subject::Unproven => "nobody",
    }
}

/// Write `subject`: `pipe`, `nobody`, `link:<zid>` for a zid a link's key proved and
/// `sealed:<zid>` for one a sealed command's key proved.
pub fn write_subject<W: TextOut + ?Sized>(out: &mut W, subject: &Subject) {
    out.push_str(subject_head(subject));
    if let Subject::Verified(zid) | Subject::Sealed(zid) = subject {
        write_zid(out, zid);
    }
}

/// Write `zid` as a key spells it: the lowercase hex of the number its bytes are, least
/// significant first.
fn write_zid<W: TextOut + ?Sized>(out: &mut W, zid: &Zid) {
    out.push_hex_u128(u128::from_le_bytes(*zid));
}

/// One decision as its record says it: the row, its sequence number in the record, and the key
/// the request arrived on where the record keeps one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecisionLine<'a> {
    /// The decision's sequence number in its record: 1 for the first decision.
    pub made: u32,
    /// The decision.
    pub decided: &'a Decided,
    /// The key the request arrived on, or `None` for a record that keeps none.
    pub key: Option<&'a str>,
}

impl DecisionLine<'_> {
    /// Write the line, with no line end.
    pub fn write<W: TextOut + ?Sized>(&self, out: &mut W) {
        let Decided {
            subject,
            verb,
            peer,
            detail,
            channel,
            decision,
        } = self.decided;
        out.push_str("made=");
        out.push_u64(u64::from(self.made));
        out.push_str(" subject=");
        write_subject(out, subject);
        out.push_str(" verb=");
        out.push_str(verb_word(*verb));
        if let Some(peer) = peer {
            out.push_str(" peer=");
            write_zid(out, peer);
        }
        if let Some(generation) = detail.generation() {
            out.push_str(" generation=");
            out.push_u64(generation);
        }
        out.push_str(" channel=");
        out.push_str(channel_word(*channel));
        out.push_str(" decision=");
        out.push_str(decision_word(*decision));
        out.push_str(" reason=");
        out.push_str(reason_word(*decision));
        if let Some(digest) = detail.digest() {
            out.push_str(" digest=");
            for byte in digest {
                for nibble in [byte.checked_shr(4).unwrap_or(0), byte & 0x0f] {
                    out.push(char::from_digit(u32::from(nibble), 16).unwrap_or('0'));
                }
            }
        }
        if let Some(key) = self.key {
            out.push_str(" key=");
            out.push_str(key);
        }
    }
}

/// The line as [`DecisionLine::write`] writes it, for a log.
impl fmt::Display for DecisionLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        display_with(f, |out| self.write(out))
    }
}

/// Run `write` into `f`: a writer of this module, which takes a [`TextOut`], made a
/// `Display`.
pub(crate) fn display_with(
    f: &mut fmt::Formatter<'_>,
    write: impl FnOnce(&mut dyn TextOut),
) -> fmt::Result {
    let mut out = Formatted { f, failed: false };
    write(&mut out);
    if out.failed {
        Err(fmt::Error)
    } else {
        Ok(())
    }
}

/// A formatter as a [`TextOut`]: a write it refuses is remembered, since `TextOut::push_str`
/// answers nothing.
struct Formatted<'a, 'b> {
    f: &'a mut fmt::Formatter<'b>,
    failed: bool,
}

impl fmt::Write for Formatted<'_, '_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let written = self.f.write_str(s);
        self.failed |= written.is_err();
        written
    }
}

impl TextOut for Formatted<'_, '_> {}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::lifecycle_monitor::{Detail, Generation};
    use crate::text_out::FixedText;
    use std::string::ToString;

    const SEALED: Zid = [0x2f; 16];
    /// The zid whose number is 1: its first byte is the least significant.
    const ONE: Zid = [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

    fn line(made: u32, decided: &Decided, key: Option<&str>) -> std::string::String {
        let mut out: FixedText<256> = FixedText::new();
        DecisionLine { made, decided, key }.write(&mut out);
        out.finish().expect("a line fits").to_string()
    }

    /// Every word is lower snake case and no two words of one field are the same.
    fn held(words: &[&str]) {
        for (at, word) in words.iter().enumerate() {
            assert!(
                !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
                "{word:?} is not lower snake case"
            );
            assert!(!words[at + 1..].contains(word), "{word:?} names two values");
        }
    }

    /// The table, pinned: each value of each field maps to its word. Red if a word changed, which
    /// every reader of the record would read as another value. A new variant fails to compile in
    /// the table's own match until it has a word, and is then missing here.
    #[test]
    fn every_value_has_its_word() {
        let verbs = [
            (Verb::Open, "open"),
            (Verb::Close, "close"),
            (Verb::Reset, "reset"),
            (Verb::Status, "status"),
            (Verb::Configure, "configure"),
        ];
        let channels = [
            (Channel::Pipe, "pipe"),
            (Channel::Query, "query"),
            (Channel::Push, "push"),
            (Channel::AdminWrite, "admin_write"),
        ];
        let grounds = [
            (Grounds::PipeOwner, "pipe_owner"),
            (Grounds::Granted, "granted"),
            (Grounds::GrantedForKey, "granted_for_key"),
            (Grounds::GrantedToAnyone, "granted_to_anyone"),
        ];
        let refusals = [
            (Refusal::NotBound, "not_bound"),
            (Refusal::PipeNotPermitted, "pipe_not_permitted"),
            (Refusal::Unproven, "unproven"),
            (Refusal::NotListed, "not_listed"),
            (Refusal::OutsideGrant, "outside_grant"),
            (Refusal::NotFresh, "not_fresh"),
        ];
        for (verb, word) in verbs {
            assert_eq!(verb_word(verb), word, "{verb:?}");
        }
        for (channel, word) in channels {
            assert_eq!(channel_word(channel), word, "{channel:?}");
        }
        for (ground, word) in grounds {
            assert_eq!(grounds_word(ground), word, "{ground:?}");
            assert_eq!(reason_word(Decision::Permit(ground)), word);
            assert_eq!(decision_word(Decision::Permit(ground)), "permit");
        }
        for (refusal, word) in refusals {
            assert_eq!(refusal_word(refusal), word, "{refusal:?}");
            assert_eq!(reason_word(Decision::Deny(refusal)), word);
            assert_eq!(decision_word(Decision::Deny(refusal)), "deny");
        }
        held(&verbs.map(|(_, word)| word));
        held(&channels.map(|(_, word)| word));
        let mut reasons: std::vec::Vec<&str> = grounds.map(|(_, word)| word).to_vec();
        reasons.extend(refusals.map(|(_, word)| word));
        held(&reasons);
    }

    /// The subjects: two words, and a zid after the prefix of the key that proved it, spelled as
    /// a key spells a zid. Red if a subject were spelled as its enum is.
    #[test]
    fn every_subject_has_its_word() {
        let said = |subject: Subject| {
            let mut out: FixedText<64> = FixedText::new();
            write_subject(&mut out, &subject);
            out.finish().expect("fits").to_string()
        };
        assert_eq!(said(Subject::Pipe), "pipe");
        assert_eq!(said(Subject::Unproven), "nobody");
        assert_eq!(said(Subject::Verified(ONE)), "link:1");
        assert_eq!(
            said(Subject::Sealed(SEALED)),
            "sealed:2f2f2f2f2f2f2f2f2f2f2f2f2f2f2f2f"
        );
    }

    /// Two whole lines, byte for byte: a refusal with no generation and no key, as a fixed node's
    /// ring writes it, and a permit with every field, as a heap node's log writes it. Red if a
    /// field moved, was renamed or lost its separator.
    #[test]
    fn a_decision_is_one_line_of_words() {
        let refused = Decided {
            subject: Subject::Sealed(SEALED),
            verb: Verb::Close,
            peer: Some(SEALED),
            detail: Detail::None,
            channel: Channel::Query,
            decision: Decision::Deny(Refusal::NotListed),
        };
        assert_eq!(
            line(3, &refused, None),
            "made=3 subject=sealed:2f2f2f2f2f2f2f2f2f2f2f2f2f2f2f2f verb=close \
             peer=2f2f2f2f2f2f2f2f2f2f2f2f2f2f2f2f channel=query decision=deny reason=not_listed"
        );
        let permitted = Decided {
            subject: Subject::Unproven,
            verb: Verb::Reset,
            peer: Some(ONE),
            detail: Detail::Generation(Generation::new(7)),
            channel: Channel::Push,
            decision: Decision::Permit(Grounds::GrantedToAnyone),
        };
        assert_eq!(
            line(u32::MAX, &permitted, Some("@/a1/peer/session/reset/7/1")),
            "made=4294967295 subject=nobody verb=reset peer=1 generation=7 channel=push \
             decision=permit reason=granted_to_anyone key=@/a1/peer/session/reset/7/1"
        );
        // A peer that did not read as a zid is left out, and the line is the one `Display` writes.
        let unread = Decided {
            peer: None,
            ..refused
        };
        let shown = DecisionLine {
            made: 1,
            decided: &unread,
            key: None,
        }
        .to_string();
        assert_eq!(shown, line(1, &unread, None));
        assert!(!shown.contains("peer="), "{shown}");
    }

    /// A write keeps the first sixteen bytes of its value's digest, written after the reason and
    /// before the key, two lowercase hex digits a byte in order. Red if the digest moved, lost its
    /// separator or were spelled as a number.
    #[test]
    fn a_write_names_its_value_by_its_digest() {
        let mut digest = [0u8; 16];
        for (at, byte) in (0u8..).zip(digest.iter_mut()) {
            *byte = at.wrapping_mul(17);
        }
        let written = Decided {
            subject: Subject::Sealed(SEALED),
            verb: Verb::Configure,
            peer: None,
            detail: Detail::Digest(digest),
            channel: Channel::Query,
            decision: Decision::Permit(Grounds::GrantedForKey),
        };
        assert_eq!(
            line(9, &written, Some("@/a1/peer/config/connect/endpoints")),
            "made=9 subject=sealed:2f2f2f2f2f2f2f2f2f2f2f2f2f2f2f2f verb=configure \
             channel=query decision=permit reason=granted_for_key \
             digest=00112233445566778899aabbccddeeff key=@/a1/peer/config/connect/endpoints"
        );
    }
}
