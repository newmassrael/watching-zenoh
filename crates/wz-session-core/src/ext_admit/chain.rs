// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one chain hook of this crate: how a participant's read of a message reads its extension
//! chains.
//!
//! Which entries a chain admits is its document's (`<sce:admission-set>` and `<sce:known>`,
//! docs/size/steps/codec-parity.md section 11.4): the read judges each entry before it shows it
//! here, by the set of rules this hook names, and the cursor holds the one it refused: a network
//! and a transport message by the admission the build's rules are, as a type
//! ([`ChainAdmission::judged`]), and a scouting message by a set on the cursor
//! (`ChainAdmission::judged_by_set`). What the hook holds of the rule is the values a codec
//! cannot state ([`ChainAdmission::refuses`]).

#[cfg(any(test, wz_set_judged))]
use super::ScoutingExtRule;
use super::{ChainRules, ExtAdmission, ExtCarrier};
use crate::parse_error::InboundParseError;
#[cfg(any(test, wz_set_judged))]
use sce_forge_runtime::codec::AdmissionSet;
#[cfg(not(feature = "ext-body-rules"))]
use sce_forge_runtime::codec::{ByDocument, JudgedBy};
use sce_forge_runtime::codec::{
    ChainHook, ChainSite, CodecError, EntryRefused, Refusal, RefusedEntry, SceCursor, SceReader,
};
use wz_codecs::ext_entry::ExtEntryView;

/// The hook a read by [`ChainAdmission::judged`] is handed. A build whose rules are the documents'
/// alone names them as a type, so each chain is read straight, in place where its codec is hot; a
/// build that holds C33's rules besides chooses the set as a session opens, so its reads are the
/// walker's, by the hook the other reads of the build show.
#[cfg(not(feature = "ext-body-rules"))]
pub(crate) type ReadHook<'h, 'a> = JudgedBy<'h, ByDocument, ChainAdmission<'a>>;
#[cfg(feature = "ext-body-rules")]
pub(crate) type ReadHook<'h, 'a> = ChainAdmission<'a>;

/// What a generated read that judges a chain as it reads it (a view's `decode_with`) shows each
/// entry to, decoded. One concrete type for every message, so the generated read is instantiated
/// once for every message that reads through it; a hook type per reader is one more copy of each
/// generated read it reaches.
///
/// An entry the chain's document refuses, or this hook does ([`Self::refuses`]), ends the read:
/// the first is the message's refusal, kept here and answered by [`Self::named`]. The hook also
/// answers what the session takes of a handshake chain (`inbound::ChainAnswers`), holds the first
/// refusal of keeping an entry until the read is done ([`Self::finish`]). Every entry a reader
/// reads is one its message's view keeps.
pub(crate) struct ChainAdmission<'a> {
    /// The rules the chains are judged by, in a build that judges one by a set of them.
    #[cfg(any(test, wz_set_judged))]
    rules: ChainRules,
    /// What an unknown mandatory entry of a scouting message does.
    #[cfg(all(
        feature = "scouting-active",
        feature = "alloc",
        feature = "codec-scout",
        feature = "codec-hello",
        target_has_atomic = "ptr"
    ))]
    scouting: ScoutingExtRule,
    /// What the read refused the message for, the entry its chain refused.
    #[cfg_attr(not(feature = "storage-profile"), allow(dead_code))]
    refusal: Option<ExtAdmission>,
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile",
        any(
            feature = "codec-init-body",
            feature = "codec-open-body",
            feature = "codec-close",
            feature = "codec-keep-alive"
        )
    ))]
    answers: crate::inbound::ChainAnswers<'a>,
    /// Whether the read showed a region entry: the name is taken from the view once the read is
    /// done.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile",
        feature = "codec-init-body",
        feature = "handshake-regions"
    ))]
    region: bool,
    /// Whether the chain is one the slot profile keeps.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "session-slot",
        any(
            feature = "codec-init-body",
            feature = "codec-open-body",
            feature = "codec-close",
            feature = "codec-keep-alive"
        )
    ))]
    kept: bool,
    /// The first refusal of keeping an entry, as the slot profile's keeping answers it.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "session-slot",
        any(
            feature = "codec-init-body",
            feature = "codec-open-body",
            feature = "codec-close",
            feature = "codec-keep-alive"
        )
    ))]
    refused: Option<InboundParseError>,
    /// The frame the read's chain lies in, which a handshake's answers borrow.
    _frame: core::marker::PhantomData<&'a ()>,
}

impl<'a> ChainAdmission<'a> {
    /// The chains of the message `carrier` names, judged by `rules`, before the read shows an
    /// entry.
    pub(crate) fn new(rules: ChainRules, carrier: ExtCarrier) -> Self {
        // The slot profile alone asks which message it is, and a build that judges by a set of
        // rules which they are.
        let _ = (rules, carrier);
        Self {
            #[cfg(any(test, wz_set_judged))]
            rules,
            #[cfg(all(
                feature = "scouting-active",
                feature = "alloc",
                feature = "codec-scout",
                feature = "codec-hello",
                target_has_atomic = "ptr"
            ))]
            scouting: ScoutingExtRule::Refuse,
            refusal: None,
            #[cfg(all(
                feature = "codec-frame",
                feature = "session-unicast",
                feature = "storage-profile",
                any(
                    feature = "codec-init-body",
                    feature = "codec-open-body",
                    feature = "codec-close",
                    feature = "codec-keep-alive"
                )
            ))]
            answers: crate::inbound::ChainAnswers::NONE,
            #[cfg(all(
                feature = "codec-frame",
                feature = "session-unicast",
                feature = "storage-profile",
                feature = "codec-init-body",
                feature = "handshake-regions"
            ))]
            region: false,
            #[cfg(all(
                feature = "codec-frame",
                feature = "session-unicast",
                feature = "session-slot",
                any(
                    feature = "codec-init-body",
                    feature = "codec-open-body",
                    feature = "codec-close",
                    feature = "codec-keep-alive"
                )
            ))]
            kept: keeps_chain(carrier),
            #[cfg(all(
                feature = "codec-frame",
                feature = "session-unicast",
                feature = "session-slot",
                any(
                    feature = "codec-init-body",
                    feature = "codec-open-body",
                    feature = "codec-close",
                    feature = "codec-keep-alive"
                )
            ))]
            refused: None,
            _frame: core::marker::PhantomData,
        }
    }

    /// The chain of the scouting message `mid`, whose unknown mandatory entries `rule` refuses or
    /// reads past.
    #[cfg(all(
        feature = "scouting-active",
        feature = "alloc",
        feature = "codec-scout",
        feature = "codec-hello",
        target_has_atomic = "ptr"
    ))]
    pub(crate) fn scouting(rules: ChainRules, rule: ScoutingExtRule, mid: u8) -> Self {
        Self {
            scouting: rule,
            ..Self::new(rules, ExtCarrier::Scouting(mid))
        }
    }

    /// What `read` reads from `cursor`, shown this hook, with the entries of every chain it
    /// reaches judged by the build's admission named as a type ([`ReadHook`]), and the entry that
    /// admission refused kept here for [`Self::named`]. The cursor's admission is the read's alone:
    /// it holds its own after it. Not for a scouting message, whose rule is another set
    /// (`Self::judged_by_set`).
    #[inline(always)]
    pub(crate) fn judged<T, E>(
        &mut self,
        cursor: &mut SceCursor<'a>,
        read: impl FnOnce(&mut SceCursor<'a>, &mut ReadHook<'_, 'a>) -> Result<T, E>,
    ) -> Result<T, E> {
        #[cfg(not(feature = "ext-body-rules"))]
        {
            let read = cursor.judged_by(ByDocument, self, read);
            if read.is_err() {
                self.keep_refused(cursor);
            }
            read
        }
        #[cfg(feature = "ext-body-rules")]
        self.judged_by_set(cursor, read)
    }

    /// [`Self::judged`] by the set this hook's rules choose, a value the cursor carries: a scouting
    /// message's read, whose unknown mandatory entries its window's rule refuses or reads past, and
    /// every read of a build that holds C33's rules besides the documents'.
    #[cfg(any(wz_set_judged, all(test, feature = "alloc", feature = "codec-frame")))]
    #[inline(always)]
    pub(crate) fn judged_by_set<T, E>(
        &mut self,
        cursor: &mut SceCursor<'a>,
        read: impl FnOnce(&mut SceCursor<'a>, &mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        let set = self.set();
        let read = wz_codecs::read_judged_by(cursor, Some(set), |cursor| read(cursor, self));
        if read.is_err() {
            self.keep_refused(cursor);
        }
        read
    }

    /// What `read` reads of the one frame at `cursor`, shown this hook, with the entries of every
    /// chain it reaches judged as [`Self::judged`] judges them.
    #[inline(always)]
    #[cfg_attr(
        not(any(
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                any(feature = "session-unicast", wz_group_frames)
            ),
            all(feature = "codec-frame", test, feature = "alloc")
        )),
        allow(dead_code)
    )]
    pub(crate) fn read<T>(
        &mut self,
        cursor: &mut SceCursor<'a>,
        read: impl FnOnce(&mut SceReader<'a>, &mut ReadHook<'_, 'a>) -> T,
    ) -> Result<T, CodecError> {
        #[cfg(not(feature = "ext-body-rules"))]
        {
            let read = cursor.read_frame_by(ByDocument, self, read);
            if read.is_err() {
                self.keep_refused(cursor);
            }
            read
        }
        #[cfg(feature = "ext-body-rules")]
        self.judged_by_set(cursor, |cursor, hook| {
            cursor.read_frame(|reader| read(reader, hook))
        })
    }

    /// Keep the entry the read `cursor` made last refused, where it refused one.
    #[inline(always)]
    fn keep_refused(&mut self, cursor: &SceCursor<'a>) {
        if let Some((_, refused)) = cursor.refused() {
            self.refuse(refused);
        }
    }

    /// What a read shown this hook refused its message for, where it refused it with `error`: the
    /// entry the chain refused, named, or `error` itself.
    #[cfg_attr(not(feature = "storage-profile"), allow(dead_code))]
    pub(crate) fn named(&self, error: InboundParseError) -> InboundParseError {
        match self.refusal.and_then(ExtAdmission::refusal) {
            Some(refusal) => refusal,
            None => error,
        }
    }

    /// What `read`, a read shown this hook, answers of its message, its refusal named
    /// ([`Self::named`]). Out of line: one body for every read. Called by the lent readers of the
    /// network messages and by the in-place reads of a Frame's and a Fragment's head, in the forms
    /// that compile one.
    #[inline(never)]
    #[cfg_attr(
        not(any(
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                any(feature = "session-unicast", wz_group_frames)
            ),
            all(
                feature = "codec-frame",
                test,
                feature = "alloc",
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "rx-control"
                ),
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "codec-request",
                    all(feature = "codec-response", feature = "rx-response"),
                    all(feature = "codec-response-final", feature = "rx-response"),
                    feature = "rx-control"
                )
            )
        )),
        allow(dead_code)
    )]
    pub(crate) fn admitted(&self, read: Result<(), CodecError>) -> Result<(), InboundParseError> {
        read.map_err(|error| self.named(InboundParseError::Codec(error)))
    }

    /// What the read refused the message for, the entry its chain refused; `None` where it
    /// refused none. Asked by the owned read of a Push alone, which reads a refused Push again
    /// for an observer.
    #[cfg(all(
        feature = "alloc",
        feature = "storage-profile",
        feature = "codec-frame",
        feature = "codec-push"
    ))]
    pub(crate) fn refusal(&self) -> Option<ExtAdmission> {
        self.refusal
    }

    /// The verdict on the chains of the message the read read: the entry it refused, admissible
    /// where it refused none.
    #[cfg(all(test, feature = "alloc", feature = "codec-frame"))]
    pub(crate) fn verdict(&self) -> ExtAdmission {
        self.refusal.unwrap_or(ExtAdmission::Admissible)
    }

    /// One entry the read showed, admitted by its chain's document: refused for a value the
    /// document cannot state, or taken. Out of line: one body for every read that shows its chains
    /// to this hook.
    #[inline(never)]
    fn show(&mut self, site: ChainSite, entry: &ExtEntryView<'a>) -> Result<(), EntryRefused> {
        if let Some(refusal) = self.refuses(site, entry) {
            self.refusal = Some(refusal);
            return Err(EntryRefused);
        }
        self.take(site, entry);
        Ok(())
    }

    /// What the rule refuses of `entry`, which the document of the chain `site` admitted: a value
    /// the language of the documents has no statement of. Under every set the target of a Request
    /// past the three that are one, an identity no other message knows; under C33's, whatever the
    /// rule says of the entry.
    #[inline(always)]
    fn refuses(&self, site: ChainSite, entry: &ExtEntryView<'a>) -> Option<ExtAdmission> {
        #[cfg(feature = "ext-body-rules")]
        if self.rules.adds_body_rules() {
            let judged = super::JudgedEntry::of(entry);
            return super::judge_entry(self.rules, carrier_of(site)?, judged);
        }
        #[cfg(feature = "codec-request")]
        if crate::ext_header::ext_eid(entry.header) == super::TARGET_EID
            && crate::ext_view::ExtEntryView::zint(entry).is_some_and(|target| target > 2)
        {
            return Some(ExtAdmission::MalformedExt {
                eid: super::TARGET_EID,
            });
        }
        let _ = (site, entry);
        None
    }

    /// Take what the readers of the message read of `entry`.
    #[inline(always)]
    fn take(&mut self, site: ChainSite, entry: &ExtEntryView<'a>) {
        // The slot profile keeps a handshake chain, and refuses an entry its keeping refuses.
        #[cfg(all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "session-slot",
            any(
                feature = "codec-init-body",
                feature = "codec-open-body",
                feature = "codec-close",
                feature = "codec-keep-alive"
            )
        ))]
        if self.kept && self.refused.is_none() && crate::ext_chain::reads_received_ext(entry.header)
        {
            if let Err(refused) = crate::ext_chain::received_entry(entry) {
                self.refused = Some(refused);
            }
        }
        #[cfg(all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "storage-profile",
            any(
                feature = "codec-init-body",
                feature = "codec-open-body",
                feature = "codec-close",
                feature = "codec-keep-alive"
            )
        ))]
        self.answers.note_shown(entry);
        #[cfg(all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "storage-profile",
            feature = "codec-init-body",
            feature = "handshake-regions"
        ))]
        if crate::ext_header::ext_eid(entry.header)
            == crate::ext_header::ext_eid(crate::extregion::REGION_NAME_EXT_HEADER)
        {
            self.region = true;
        }
        let _ = (site, entry);
    }

    /// What the readers of the chain the read showed take of it, or the refusal of keeping an
    /// entry: asked after the read's own refusals of the message, in the decoder's order.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile",
        any(
            feature = "codec-init-body",
            feature = "codec-open-body",
            feature = "codec-close",
            feature = "codec-keep-alive"
        )
    ))]
    pub(crate) fn finish(&mut self) -> Result<crate::inbound::ChainAnswers<'a>, InboundParseError> {
        #[cfg(all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "session-slot",
            any(
                feature = "codec-init-body",
                feature = "codec-open-body",
                feature = "codec-close",
                feature = "codec-keep-alive"
            )
        ))]
        if let Some(refused) = self.refused {
            return Err(refused);
        }
        Ok(self.answers)
    }

    /// [`Self::finish`] with the region name read off `walk`, the walk of the chain the read showed:
    /// the last entry that names one, and no walk of a chain that carries none.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile",
        feature = "codec-init-body",
        feature = "handshake-regions"
    ))]
    pub(crate) fn finish_over(
        &mut self,
        walk: impl Iterator<Item = ExtEntryView<'a>>,
    ) -> Result<crate::inbound::ChainAnswers<'a>, InboundParseError> {
        let mut answers = self.finish()?;
        if self.region {
            let eid = crate::ext_header::ext_eid(crate::extregion::REGION_NAME_EXT_HEADER);
            if let Some(region) = crate::ext_view::last_by_eid_in(walk, eid) {
                answers.note_region(&region);
            }
        }
        Ok(answers)
    }

    /// The set of rules every chain of the message is judged by.
    #[cfg(any(test, wz_set_judged))]
    #[inline(always)]
    fn set(&self) -> &'static AdmissionSet {
        #[cfg(all(
            feature = "scouting-active",
            feature = "alloc",
            feature = "codec-scout",
            feature = "codec-hello",
            target_has_atomic = "ptr"
        ))]
        let scouting = self.scouting;
        #[cfg(not(all(
            feature = "scouting-active",
            feature = "alloc",
            feature = "codec-scout",
            feature = "codec-hello",
            target_has_atomic = "ptr"
        )))]
        let scouting = ScoutingExtRule::Refuse;
        admission_set(self.rules, scouting)
    }

    /// Keep what the read refused, the entry of the chain's document.
    #[inline(never)]
    fn refuse(&mut self, refused: RefusedEntry) {
        self.refusal = Some(ExtAdmission::of_refused(refused));
    }
}

impl ExtAdmission {
    /// The verdict on a chain whose document refused the entry `refused`.
    fn of_refused(refused: RefusedEntry) -> Self {
        // An extension's identity is the low seven bits of a byte.
        let [eid, ..] = refused.identity.to_le_bytes();
        match refused.why {
            Refusal::UnknownMandatory => Self::UnknownMandatory { eid },
            Refusal::Reserved => Self::ReservedEncoding { eid },
            _ => Self::MalformedExt { eid },
        }
    }
}

/// The set of rules a chain is judged by under `rules`, its unknown mandatory entries as
/// `scouting` says: the sets of the documents by these names (`pico`, `strict` and the two a
/// scouting message reads past by), which a test holds these to.
#[cfg(any(test, wz_set_judged))]
#[inline(always)]
const fn admission_set(rules: ChainRules, scouting: ScoutingExtRule) -> &'static AdmissionSet {
    match (rules.adds_body_rules(), scouting) {
        (false, ScoutingExtRule::Refuse) => &AdmissionSet::DOCUMENT,
        (false, ScoutingExtRule::ReadPast) => &AdmissionSet {
            refuse_unknown_mandatory: false,
            refuse_reserved: false,
            refuse_unread_body: false,
            refuse_unknown: false,
            bodies: &[],
        },
        (true, ScoutingExtRule::Refuse) => &AdmissionSet {
            refuse_unknown_mandatory: true,
            refuse_reserved: true,
            refuse_unread_body: true,
            refuse_unknown: false,
            bodies: &[],
        },
        (true, ScoutingExtRule::ReadPast) => &AdmissionSet {
            refuse_unknown_mandatory: false,
            refuse_reserved: true,
            refuse_unread_body: true,
            refuse_unknown: false,
            bodies: &[],
        },
    }
}

/// The carrier the chain `site` is judged against by the rules of C33 past what its document says:
/// a network message's or a body's, and none for a transport or a scouting message's, whose
/// documents say the whole rule, nor for a Reply's, whose document names no identity, so the hook
/// is shown none of its entries. A chain is asked by the constant its codec names it by, not by
/// what a site holds, which is the codec runtime's.
#[cfg(feature = "ext-body-rules")]
fn carrier_of(site: ChainSite) -> Option<ExtCarrier> {
    #[cfg(feature = "codec-declare")]
    use super::DeclarationKind as K;
    use super::{NetworkEnvelope as N, ZenohBody as Z};
    use wz_codecs as codecs;
    Some(match site {
        #[cfg(feature = "codec-push")]
        codecs::push::PUSH_EXTENSIONS_SITE => ExtCarrier::Network(N::Push),
        #[cfg(feature = "codec-request")]
        codecs::request::REQUEST_EXTENSIONS_SITE => ExtCarrier::Network(N::Request),
        #[cfg(feature = "codec-response")]
        codecs::response::RESPONSE_EXTENSIONS_SITE => ExtCarrier::Network(N::Response),
        #[cfg(feature = "codec-response-final")]
        codecs::response_final::RESPONSE_FINAL_EXTENSIONS_SITE => {
            ExtCarrier::Network(N::ResponseFinal)
        }
        codecs::interest::INTEREST_EXTENSIONS_SITE => ExtCarrier::Network(N::Interest),
        #[cfg(feature = "codec-declare")]
        codecs::declare::DECLARE_EXTENSIONS_SITE => ExtCarrier::Network(N::Declare),
        codecs::oam::OAM_EXTENSIONS_SITE => ExtCarrier::Network(N::Oam),
        #[cfg(feature = "codec-declare")]
        codecs::undecl_subscriber::UNDECL_SUBSCRIBER_EXTENSIONS_SITE => {
            ExtCarrier::Declaration(K::UndeclSubscriber)
        }
        #[cfg(feature = "codec-declare")]
        codecs::undecl_queryable::UNDECL_QUERYABLE_EXTENSIONS_SITE => {
            ExtCarrier::Declaration(K::UndeclQueryable)
        }
        #[cfg(feature = "codec-declare")]
        codecs::undecl_token::UNDECL_TOKEN_EXTENSIONS_SITE => {
            ExtCarrier::Declaration(K::UndeclToken)
        }
        codecs::msg_put::MSG_PUT_EXTENSIONS_SITE => ExtCarrier::Zenoh(Z::Put),
        codecs::msg_del::MSG_DEL_EXTENSIONS_SITE => ExtCarrier::Zenoh(Z::Del),
        #[cfg(feature = "codec-response")]
        codecs::err::ERR_EXTENSIONS_SITE => ExtCarrier::Zenoh(Z::Err),
        _ => return None,
    })
}

/// Whether the slot profile keeps the chain of the message `carrier` names, and so refuses an
/// entry its keeping refuses: a handshake message's, whose read the step takes the chain of. A
/// JOIN or a transport OAM is read past and keeps nothing, and a network message's
/// chain is kept by its own read, so the keeping is neither asked of them nor paid for.
#[cfg(all(
    feature = "codec-frame",
    feature = "session-unicast",
    feature = "session-slot",
    any(
        feature = "codec-init-body",
        feature = "codec-open-body",
        feature = "codec-close",
        feature = "codec-keep-alive"
    )
))]
const fn keeps_chain(carrier: ExtCarrier) -> bool {
    use wz_codecs::wire_const::{T_MID_CLOSE, T_MID_INIT, T_MID_KEEP_ALIVE, T_MID_OPEN};
    matches!(
        carrier,
        ExtCarrier::Transport(T_MID_INIT | T_MID_OPEN | T_MID_CLOSE | T_MID_KEEP_ALIVE)
    )
}

/// The hook as the generated read shows it a chain's entries, judged by the set of rules the
/// read names ([`ChainAdmission::judged`]). These impls are the one place the hook names the codec runtime's
/// trait.
impl<'a> ChainHook<'a, ExtEntryView<'a>> for ChainAdmission<'a> {
    #[inline(always)]
    fn entry(
        &mut self,
        site: ChainSite,
        entry: &ExtEntryView<'a>,
        _bytes: &'a [u8],
    ) -> Result<(), EntryRefused> {
        self.show(site, entry)
    }
}

/// No body of a chain's entries is read to judge it, so every body view is shown nothing.
impl<'f, B: ?Sized> sce_forge_runtime::codec::BodyHook<'f, B> for ChainAdmission<'_> {
    const SHOWS: bool = false;
}

/// The hook shown a Query's chain, whose entries are the Query's own form of an extension, judged
/// by its document as every other chain's are, by the set its rules choose, and under C33's rules
/// the hook judges what the document cannot state.
#[cfg(all(
    feature = "codec-frame",
    feature = "request-query",
    any(
        all(test, feature = "alloc"),
        feature = "session-unicast",
        wz_group_frames
    )
))]
impl<'a> ChainHook<'a, wz_codecs::query_ext_entry::QueryExtEntryView<'a>> for ChainAdmission<'a> {
    #[inline(always)]
    fn entry(
        &mut self,
        _site: ChainSite,
        entry: &wz_codecs::query_ext_entry::QueryExtEntryView<'a>,
        _bytes: &'a [u8],
    ) -> Result<(), EntryRefused> {
        #[cfg(feature = "ext-body-rules")]
        if self.rules.adds_body_rules() {
            let query = ExtCarrier::Zenoh(super::ZenohBody::Query);
            if let Some(refusal) =
                super::judge_entry(self.rules, query, super::JudgedEntry::of(entry))
            {
                self.refusal = Some(refusal);
                return Err(EntryRefused);
            }
        }
        let _ = entry;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(all(feature = "alloc", feature = "codec-frame", feature = "codec-declare"))]
    use crate::ext_admit::DeclarationKind;
    use crate::ext_admit::NetworkEnvelope;
    #[cfg(any(
        all(feature = "alloc", feature = "codec-frame"),
        all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "session-slot",
            any(
                feature = "codec-init-body",
                feature = "codec-open-body",
                feature = "codec-close",
                feature = "codec-keep-alive"
            )
        )
    ))]
    use wz_codecs::wire_const;

    /// The sets of rules this build judges a chain by.
    fn every_rules() -> &'static [ChainRules] {
        &[
            ChainRules::PICO,
            #[cfg(feature = "ext-body-rules")]
            ChainRules::BODY,
        ]
    }

    /// Each chain C33 has a rule of its own for is the one its codec names, and a chain whose
    /// document says the whole rule is none. Turned red by two rows of `carrier_of` exchanged, by
    /// one that names another chain of the codec's set, and by a row left out.
    #[cfg(feature = "ext-body-rules")]
    #[test]
    fn a_chain_is_judged_as_the_carrier_its_codec_names() {
        #[cfg(feature = "codec-declare")]
        use super::super::DeclarationKind as K;
        use super::super::{NetworkEnvelope as N, ZenohBody as Z};
        use wz_codecs as codecs;
        let named = [
            #[cfg(feature = "codec-push")]
            (
                codecs::push::PUSH_EXTENSIONS_SITE,
                ExtCarrier::Network(N::Push),
            ),
            #[cfg(feature = "codec-request")]
            (
                codecs::request::REQUEST_EXTENSIONS_SITE,
                ExtCarrier::Network(N::Request),
            ),
            #[cfg(feature = "codec-response")]
            (
                codecs::response::RESPONSE_EXTENSIONS_SITE,
                ExtCarrier::Network(N::Response),
            ),
            #[cfg(feature = "codec-response-final")]
            (
                codecs::response_final::RESPONSE_FINAL_EXTENSIONS_SITE,
                ExtCarrier::Network(N::ResponseFinal),
            ),
            (
                codecs::interest::INTEREST_EXTENSIONS_SITE,
                ExtCarrier::Network(N::Interest),
            ),
            #[cfg(feature = "codec-declare")]
            (
                codecs::declare::DECLARE_EXTENSIONS_SITE,
                ExtCarrier::Network(N::Declare),
            ),
            (
                codecs::oam::OAM_EXTENSIONS_SITE,
                ExtCarrier::Network(N::Oam),
            ),
            #[cfg(feature = "codec-declare")]
            (
                codecs::undecl_subscriber::UNDECL_SUBSCRIBER_EXTENSIONS_SITE,
                ExtCarrier::Declaration(K::UndeclSubscriber),
            ),
            #[cfg(feature = "codec-declare")]
            (
                codecs::undecl_queryable::UNDECL_QUERYABLE_EXTENSIONS_SITE,
                ExtCarrier::Declaration(K::UndeclQueryable),
            ),
            #[cfg(feature = "codec-declare")]
            (
                codecs::undecl_token::UNDECL_TOKEN_EXTENSIONS_SITE,
                ExtCarrier::Declaration(K::UndeclToken),
            ),
            (
                codecs::msg_put::MSG_PUT_EXTENSIONS_SITE,
                ExtCarrier::Zenoh(Z::Put),
            ),
            (
                codecs::msg_del::MSG_DEL_EXTENSIONS_SITE,
                ExtCarrier::Zenoh(Z::Del),
            ),
            #[cfg(feature = "codec-response")]
            (codecs::err::ERR_EXTENSIONS_SITE, ExtCarrier::Zenoh(Z::Err)),
        ];
        for (site, carrier) in named {
            assert_eq!(carrier_of(site), Some(carrier), "{site:?}");
        }
        #[cfg(feature = "codec-declare")]
        assert_eq!(
            carrier_of(codecs::decl_token::DECL_TOKEN_EXTENSIONS_SITE),
            None
        );
        #[cfg(feature = "codec-response")]
        assert_eq!(carrier_of(codecs::reply::REPLY_EXTENSIONS_SITE), None);
    }

    /// The set the hook hands a read is the one its rules and its scouting rule name, and each is
    /// the set of the documents by that name, its body rules left to this hook. Turned red by a
    /// hook that answers one set whatever its rules, or by a document whose set refuses otherwise.
    #[test]
    fn the_hook_hands_the_set_its_rules_choose() {
        let chosen = |rules, scouting| *admission_set(rules, scouting);
        assert_eq!(
            chosen(ChainRules::PICO, ScoutingExtRule::Refuse),
            AdmissionSet::DOCUMENT
        );
        #[cfg(feature = "codec-keep-alive")]
        {
            use wz_codecs::transport_keep_alive::{ADMISSION_PICO, ADMISSION_STRICT};
            assert_eq!(
                chosen(ChainRules::PICO, ScoutingExtRule::Refuse),
                ADMISSION_PICO
            );
            #[cfg(feature = "ext-body-rules")]
            assert_eq!(
                chosen(ChainRules::BODY, ScoutingExtRule::Refuse),
                ADMISSION_STRICT
            );
            #[cfg(not(feature = "ext-body-rules"))]
            let _ = ADMISSION_STRICT;
        }
        #[cfg(feature = "codec-hello")]
        {
            use wz_codecs::scouting_hello::{ADMISSION_READ_PAST, ADMISSION_STRICT_READ_PAST};
            let past = ScoutingExtRule::ReadPast;
            assert_eq!(chosen(ChainRules::PICO, past), ADMISSION_READ_PAST);
            #[cfg(feature = "ext-body-rules")]
            assert_eq!(chosen(ChainRules::BODY, past), ADMISSION_STRICT_READ_PAST);
            #[cfg(not(feature = "ext-body-rules"))]
            let _ = ADMISSION_STRICT_READ_PAST;
        }
        for &rules in every_rules() {
            let hook = ChainAdmission::new(rules, ExtCarrier::Network(NetworkEnvelope::Push));
            assert_eq!(
                *hook.set(),
                chosen(rules, ScoutingExtRule::Refuse),
                "{rules:?}"
            );
        }
    }

    /// The slot profile's keeping of a chain entry is asked of the chain of a handshake message,
    /// whose read the step takes, and of no other: a JOIN or an OAM read past keeps nothing, so its
    /// read costs the heap nothing. Turned red by a `keeps_chain` that answers `true` for every
    /// transport message.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "session-slot",
        any(
            feature = "codec-init-body",
            feature = "codec-open-body",
            feature = "codec-close",
            feature = "codec-keep-alive"
        )
    ))]
    #[test]
    fn the_slot_keeping_is_asked_of_a_handshake_messages_chain_alone() {
        for mid in [
            wire_const::T_MID_INIT,
            wire_const::T_MID_OPEN,
            wire_const::T_MID_CLOSE,
            wire_const::T_MID_KEEP_ALIVE,
        ] {
            assert!(keeps_chain(ExtCarrier::Transport(mid)), "mid {mid:#x}");
        }
        for mid in [wire_const::T_MID_OAM, wire_const::T_MID_JOIN] {
            assert!(
                !keeps_chain(ExtCarrier::Transport(mid)),
                "a message read past keeps nothing: mid {mid:#x}"
            );
        }
        assert!(!keeps_chain(ExtCarrier::Network(NetworkEnvelope::Push)));
    }

    /// The chain entries every message below is read with, alone or before an entry no rule
    /// refuses: each identity, with and without the mandatory bit, in each encoding and over
    /// bodies a typed reader takes and refuses.
    #[cfg(all(feature = "alloc", feature = "codec-frame"))]
    fn chains() -> alloc::vec::Vec<alloc::vec::Vec<u8>> {
        let mut out = alloc::vec::Vec::new();
        for eid in 0..0x10u8 {
            for mandatory in [0u8, crate::ext_header::EXT_FLAG_M] {
                let shapes: [(u8, &[u8]); 11] = [
                    (0x00, &[]),
                    (0x20, &[0x02]),
                    (0x20, &[0x05]),
                    (0x40, &[0]),
                    (0x40, &[1, 0xaa]),
                    // A timestamp, one with a byte behind it, and one whose id runs past it.
                    (0x40, &[3, 1, 1, 0xaa]),
                    (0x40, &[4, 1, 1, 0xaa, 0xbb]),
                    (0x40, &[2, 1, 5]),
                    // A source info, and the wire expression of a literal.
                    (0x40, &[5, 0x10, 0xa0, 1, 1, 1]),
                    (0x40, &[3, 0x01, 0x00, 0x61]),
                    (0x60, &[]),
                ];
                for (encoding, body) in shapes {
                    let header = eid | mandatory | encoding;
                    out.push([&[header][..], body].concat());
                    out.push([&[header | 0x80][..], body, &[0x0f]].concat());
                }
            }
        }
        // An entry no rule refuses before one that is refused, and two refused.
        out.push(alloc::vec![0x8f, 0x1f]);
        out.push(alloc::vec![0x9e, 0x1f]);
        out
    }

    /// Hold what the hook makes of one message, of each of the chains it may carry, to the rule
    /// over the chain the message carries as an observer reads it: the same verdict, and a read
    /// that fails exactly where the message is refused.
    #[cfg(all(feature = "alloc", feature = "codec-frame"))]
    macro_rules! assert_judged_by_the_rule {
        ($module:ident::$name:ident, $own:expr, $carrier:expr, $head:expr, $tail:expr, $seen:ident => $chain:expr) => {{
            use sce_forge_runtime::codec::SceCursor;
            use wz_codecs::$module::$name as View;
            let mut refused = 0usize;
            for chain in chains() {
                let wire = [&$head[..], &chain[..], &$tail[..]].concat();
                let seen: Result<View<'_>, _> = SceCursor::new(&wire)
                    .observing()
                    .read_frame(|reader| View::read_with(reader, &mut wz_codecs::Observer));
                for &rules in every_rules() {
                    let mut hook = ChainAdmission::new(rules, $own);
                    let mut view = View::default();
                    let read = hook.judged_by_set(&mut SceCursor::new(&wire), |cursor, hook| {
                        View::decode_with(cursor, &mut view, hook)
                    });
                    // The reads by the build's admission, of a frame and of a cursor, are the same
                    // read.
                    let mut one = ChainAdmission::new(rules, $own);
                    let of_frame = one.read(&mut SceCursor::new(&wire), |reader, hook| {
                        View::read_with(reader, hook)
                    });
                    let mut other = ChainAdmission::new(rules, $own);
                    let of_cursor = other.judged(&mut SceCursor::new(&wire), |cursor, hook| {
                        cursor.read_frame(|reader| View::read_with(reader, hook))
                    });
                    for (named, by_type) in [(one, of_frame), (other, of_cursor)] {
                        assert_eq!(by_type.as_ref().err(), read.as_ref().err(), "{wire:02x?}");
                        assert_eq!(named.verdict(), hook.verdict(), "{rules:?} {wire:02x?}");
                        if let Ok(by_type) = &by_type {
                            assert_eq!(by_type, &view, "{rules:?} {wire:02x?}");
                        }
                    }
                    let Ok($seen) = &seen else {
                        assert!(read.is_err(), "{rules:?} {wire:02x?}");
                        continue;
                    };
                    let entries = $chain.map(|chain| crate::ext_view::walked(Some(chain)));
                    let ruled = crate::ext_admit::judge_entries(rules, $carrier, entries);
                    assert_eq!(hook.verdict(), ruled, "{rules:?} {wire:02x?}");
                    assert_eq!(read.is_err(), ruled.is_refusal(), "{rules:?} {wire:02x?}");
                    refused += usize::from(ruled.is_refusal());
                }
            }
            assert!(
                refused > 0,
                "the rule refuses some chain of {}",
                stringify!($name)
            );
        }};
    }

    /// Every chain whose document states its admission is judged by its read as the rule judges it,
    /// under each set of rules the build holds: the messages of the session. Turned red by a
    /// document that knows an identity its message does not declare, leaves one out, or states the
    /// other mandatory mark of it, or by a hook that hands a read a set its rules do not name, on
    /// the cursor or as a type.
    #[cfg(all(feature = "alloc", feature = "codec-frame"))]
    #[test]
    fn every_documented_admission_judges_as_the_hand_rule() {
        use crate::ext_admit::ExtCarrier::{Network, Transport};
        use NetworkEnvelope as N;
        let z = wire_const::FLAG_N_Z;
        let t = wire_const::FLAG_T_Z;
        // Each with the bytes before its chain and, for an OAM and a Declare, the body behind it.
        assert_judged_by_the_rule!(
            oam::OamView, Network(N::Oam), Network(N::Oam),
            [wire_const::N_MID_OAM | z, 6], [], seen => seen.extensions.as_option()
        );
        assert_judged_by_the_rule!(
            interest::InterestView, Network(N::Interest), Network(N::Interest),
            [wire_const::N_MID_INTEREST | z, 6], [], seen => seen.extensions.as_option()
        );
        let oam = Transport(wire_const::T_MID_OAM);
        assert_judged_by_the_rule!(
            transport_oam::TransportOamView, oam, oam,
            [wire_const::T_MID_OAM | t, 6], [], seen => seen.extensions.as_option()
        );
        #[cfg(feature = "codec-response-final")]
        assert_judged_by_the_rule!(
            response_final::ResponseFinalView, Network(N::ResponseFinal), Network(N::ResponseFinal),
            [wire_const::N_MID_RESPONSE_FINAL | z, 4], [], seen => seen.extensions.as_option()
        );
        #[cfg(feature = "codec-keep-alive")]
        {
            let mid = wire_const::T_MID_KEEP_ALIVE;
            assert_judged_by_the_rule!(
                transport_keep_alive::TransportKeepAliveView, Transport(mid), Transport(mid),
                [mid | t], [], seen => seen.extensions.as_option()
            );
        }
        #[cfg(feature = "codec-close")]
        {
            let mid = wire_const::T_MID_CLOSE;
            assert_judged_by_the_rule!(
                transport_close::TransportCloseView, Transport(mid), Transport(mid),
                [mid | t, 0], [], seen => seen.extensions.as_option()
            );
        }
        #[cfg(feature = "codec-init-body")]
        {
            let mid = wire_const::T_MID_INIT;
            // Version 9 and a zid of one byte.
            assert_judged_by_the_rule!(
                transport_init::TransportInitView, Transport(mid), Transport(mid),
                [mid | t, 9, 0x01, 0x07], [], seen => seen.extensions.as_option()
            );
        }
        #[cfg(feature = "codec-open-body")]
        {
            let mid = wire_const::T_MID_OPEN;
            // An OpenAck: a lease and an initial SN.
            assert_judged_by_the_rule!(
                transport_open::TransportOpenView, Transport(mid), Transport(mid),
                [mid | t | wire_const::FLAG_T_OPEN_A, 10, 3], [],
                seen => seen.extensions.as_option()
            );
        }
        #[cfg(feature = "codec-join")]
        {
            let mid = wire_const::T_MID_JOIN;
            assert_judged_by_the_rule!(
                transport_join::TransportJoinView, Transport(mid), Transport(mid),
                [mid | t, 9, 0x01, 0x07, 10, 0, 0], [], seen => seen.extensions.as_option()
            );
        }
        #[cfg(feature = "codec-hello")]
        {
            let hello = ExtCarrier::Scouting(wire_const::S_MID_HELLO);
            assert_judged_by_the_rule!(
                scouting_hello::ScoutingHelloView, hello, hello,
                [wire_const::S_MID_HELLO | t, 9, 0x01, 0x07], [],
                seen => seen.extensions.as_option()
            );
        }
    }

    /// A Query's chain, which states its admission as the others do and whose view keeps the entries
    /// a Request's dispatch reads, judged by its read as the rule judges it: the header of a Query
    /// with no consolidation and no parameters (its id 0x03), then its chain. Turned red by a
    /// document that knows an identity a Query does not declare, or by a hook that judges a Query's
    /// entry apart from the set its rules choose.
    #[cfg(all(feature = "alloc", feature = "codec-frame", feature = "request-query"))]
    #[test]
    fn a_querys_chain_judges_as_the_hand_rule() {
        let query = ExtCarrier::Zenoh(crate::ext_admit::ZenohBody::Query);
        assert_judged_by_the_rule!(
            query::QueryView, query, query,
            [0x03 | wire_const::FLAG_N_Z], [],
            seen => seen.extensions.as_option().map(core::ops::Deref::deref)
        );
    }

    /// A Declare's chains, its own and its declaration's, as
    /// [`every_documented_admission_judges_as_the_hand_rule`] holds the others: the keyexpr
    /// extension is admitted on the three undeclarations that declare it and on no other
    /// declaration.
    #[cfg(all(feature = "alloc", feature = "codec-frame", feature = "codec-declare"))]
    #[test]
    fn a_declares_chains_judge_as_the_hand_rule() {
        use wz_codecs::declare::DeclareViewVariant as B;
        use DeclarationKind as K;
        let declare = ExtCarrier::Network(NetworkEnvelope::Declare);
        let mid = wire_const::N_MID_DECLARE;
        let z = wire_const::FLAG_N_Z;
        assert_judged_by_the_rule!(
            declare::DeclareView, declare, declare,
            [mid | z], [0x1a], seen => seen.extensions.as_option()
        );
        // The declaration's chain behind a Declare with none: its header with `Z`, its id and,
        // where it names a key, the alias 5.
        macro_rules! declaration {
            ($kind:ident, $arm:ident, $head:expr) => {
                assert_judged_by_the_rule!(
                    declare::DeclareView, declare, ExtCarrier::Declaration(K::$kind), $head, [],
                    seen => match &seen.body {
                        B::$arm(declaration) => declaration.extensions.as_option(),
                        other => panic!("another declaration: {other:?}"),
                    }
                )
            };
        }
        declaration!(KeyExpr, CodecZenohDeclKexpr, [mid, 0x80, 7, 5]);
        declaration!(UndeclKeyExpr, CodecZenohUndeclKexpr, [mid, 0x81, 7]);
        declaration!(Subscriber, CodecZenohDeclSubscriber, [mid, 0x82, 7, 5]);
        declaration!(UndeclSubscriber, CodecZenohUndeclSubscriber, [mid, 0x83, 7]);
        declaration!(Queryable, CodecZenohDeclQueryable, [mid, 0x84, 7, 5]);
        declaration!(UndeclQueryable, CodecZenohUndeclQueryable, [mid, 0x85, 7]);
        declaration!(Token, CodecZenohDeclToken, [mid, 0x86, 7, 5]);
        declaration!(UndeclToken, CodecZenohUndeclToken, [mid, 0x87, 7]);
        declaration!(Final, CodecZenohDeclFinal, [mid, 0x9a]);
    }

    /// A Declare refused in both its chains reports its own first, which the read meets first.
    /// Turned red by a hook that keeps the last entry refused.
    #[cfg(all(feature = "alloc", feature = "codec-frame", feature = "codec-declare"))]
    #[test]
    fn the_first_entry_refused_names_the_refusal() {
        use wz_codecs::declare::DeclareView;
        let wire = [
            wire_const::N_MID_DECLARE | wire_const::FLAG_N_Z,
            0x1e,
            0x82,
            0x07,
            0x00,
            0x1d,
        ];
        let mut hook = ChainAdmission::new(
            ChainRules::BUILD,
            ExtCarrier::Network(NetworkEnvelope::Declare),
        );
        let mut view = DeclareView::default();
        let read = hook.judged(&mut SceCursor::new(&wire), |cursor, hook| {
            DeclareView::decode_with(cursor, &mut view, hook)
        });
        assert_eq!(
            hook.admitted(read),
            Err(InboundParseError::UnknownMandatoryExt { eid: 0x1e })
        );
    }

    /// A session that reads a Hello's unknown mandatory entry past reads the Hello, and one that
    /// refuses it does not. Turned red by a hook whose set ignores its scouting rule.
    #[cfg(all(
        feature = "scouting-active",
        feature = "alloc",
        feature = "codec-scout",
        feature = "codec-hello",
        target_has_atomic = "ptr"
    ))]
    #[test]
    fn a_hello_is_read_past_or_refused_by_the_scouting_rule() {
        use wz_codecs::scouting_hello::ScoutingHelloView;
        let mid = wz_codecs::wire_const::S_MID_HELLO;
        let wire = [mid | wz_codecs::wire_const::FLAG_T_Z, 9, 0x01, 0x07, 0x1f];
        for &rules in every_rules() {
            for (rule, taken) in [
                (ScoutingExtRule::ReadPast, true),
                (ScoutingExtRule::Refuse, false),
            ] {
                let mut hook = ChainAdmission::scouting(rules, rule, mid);
                let mut view = ScoutingHelloView::default();
                let read = hook.judged_by_set(&mut SceCursor::new(&wire), |cursor, hook| {
                    ScoutingHelloView::decode_with(cursor, &mut view, hook)
                });
                assert_eq!(read.is_ok(), taken, "{rules:?} {rule:?}");
            }
        }
    }
}
