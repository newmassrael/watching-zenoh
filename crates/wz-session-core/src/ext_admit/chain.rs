// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one chain hook of this crate: how a participant's read of a message reads its extension
//! chains.
//!
//! Which entries a chain admits is its document's (`<sce:admission-set>` and `<sce:known>`,
//! docs/size/steps/codec-parity.md section 11.4): the read judges each entry before it shows it
//! here, by the set of rules this hook hands it, and hands back the one it refused. What the hook
//! holds of the rule is the values a codec cannot state
//! ([`ChainAdmission::refuses`]), and the whole of it for a Query's chain, whose document states
//! no admission.

use super::{ChainRules, ExtAdmission, ExtCarrier, ScoutingExtRule};
use crate::parse_error::InboundParseError;
use sce_forge_runtime::codec::{
    AdmissionSet, ChainHook, ChainSite, CodecError, EntryRefused, Refusal, RefusedEntry,
};
use wz_codecs::ext_entry::ExtEntryView;

/// What a generated read that judges a chain as it reads it (a view's `decode_with`) shows each
/// entry to, decoded. One concrete type for every message, so the generated read is instantiated
/// once for every message that reads through it; a hook type per reader is one more copy of each
/// generated read it reaches.
///
/// An entry the chain's document refuses, or this hook does ([`Self::refuses`]), ends the read:
/// the first is the message's refusal, kept here and answered by [`Self::named`]. The hook also
/// answers what the session takes of a handshake chain (`inbound::ChainAnswers`), holds the first
/// refusal of keeping an entry until the read is done ([`Self::finish`]), and keeps the entries a
/// Push's delivery reads ([`Self::push`]).
pub(crate) struct ChainAdmission<'k, 'a> {
    /// The rules the chains are judged by.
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
    /// The entries a Push's delivery reads, kept as the read decodes them; `None` for a read
    /// that keeps none.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-push",
        feature = "storage-profile",
        any(
            feature = "alloc",
            all(
                feature = "rx-push",
                any(test, feature = "session-unicast", feature = "session-multicast")
            )
        ),
        any(
            test,
            all(feature = "rx-push", any(feature = "session-unicast", wz_group_frames))
        )
    ))]
    push: Option<&'k mut crate::network_message::PushExts<'a>>,
    /// The entries a Response's delivery reads, kept as the read decodes them; `None` for a read
    /// that keeps none.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-response",
        feature = "rx-response",
        feature = "storage-profile",
        any(test, feature = "session-unicast", wz_group_frames)
    ))]
    response: Option<&'k mut crate::network_message::ResponseExts<'a>>,
    /// The entries a Request's dispatch reads, kept as the read decodes them; `None` for a read
    /// that keeps none.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-request",
        feature = "rx-request",
        feature = "storage-profile",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ))]
    request: Option<&'k mut crate::network_message::RequestExts<'a>>,
    /// The frame the read's chain lies in, which a handshake's answers borrow, and the record
    /// the read keeps entries in.
    _frame: core::marker::PhantomData<(&'a (), &'k ())>,
}

impl<'k, 'a> ChainAdmission<'k, 'a> {
    /// The chains of the message `carrier` names, judged by `rules`, before the read shows an
    /// entry.
    pub(crate) fn new(rules: ChainRules, carrier: ExtCarrier) -> Self {
        // The slot profile alone asks which message it is.
        let _ = carrier;
        Self {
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
            #[cfg(all(
                feature = "codec-frame",
                feature = "codec-push",
                feature = "storage-profile",
                any(
                    feature = "alloc",
                    all(
                        feature = "rx-push",
                        any(test, feature = "session-unicast", feature = "session-multicast")
                    )
                ),
                any(
                    test,
                    all(feature = "rx-push", any(feature = "session-unicast", wz_group_frames))
                )
            ))]
            push: None,
            #[cfg(all(
                feature = "codec-frame",
                feature = "codec-response",
                feature = "rx-response",
                feature = "storage-profile",
                any(test, feature = "session-unicast", wz_group_frames)
            ))]
            response: None,
            #[cfg(all(
                feature = "codec-frame",
                feature = "codec-request",
                feature = "rx-request",
                feature = "storage-profile",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            ))]
            request: None,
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

    /// The chains of a Push, its own and its body's, keeping the entries its delivery reads in
    /// `exts`, where the record holds them: emptied first, and filled as the read shows each.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-push",
        feature = "storage-profile",
        any(
            feature = "alloc",
            all(
                feature = "rx-push",
                any(test, feature = "session-unicast", feature = "session-multicast")
            )
        ),
        any(
            test,
            all(feature = "rx-push", any(feature = "session-unicast", wz_group_frames))
        )
    ))]
    pub(crate) fn push(
        rules: ChainRules,
        exts: &'k mut crate::network_message::PushExts<'a>,
    ) -> Self {
        *exts = crate::network_message::PushExts::default();
        Self {
            push: Some(exts),
            ..Self::new(rules, ExtCarrier::Network(super::NetworkEnvelope::Push))
        }
    }

    /// The chains of a Response, its own and its Reply's body's, keeping the entries its delivery
    /// reads in `exts`, as [`Self::push`] keeps a Push's.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-response",
        feature = "rx-response",
        feature = "storage-profile",
        any(test, feature = "session-unicast", wz_group_frames)
    ))]
    pub(crate) fn response(
        rules: ChainRules,
        exts: &'k mut crate::network_message::ResponseExts<'a>,
    ) -> Self {
        *exts = crate::network_message::ResponseExts::default();
        Self {
            response: Some(exts),
            ..Self::new(rules, ExtCarrier::Network(super::NetworkEnvelope::Response))
        }
    }

    /// The chains of a Request, its own and its Query's, keeping the entries its dispatch reads in
    /// `exts`, as [`Self::push`] keeps a Push's.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-request",
        feature = "rx-request",
        feature = "storage-profile",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ))]
    pub(crate) fn request(
        rules: ChainRules,
        exts: &'k mut crate::network_message::RequestExts<'a>,
    ) -> Self {
        *exts = crate::network_message::RequestExts::default();
        Self {
            request: Some(exts),
            ..Self::new(rules, ExtCarrier::Network(super::NetworkEnvelope::Request))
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
    /// network messages alone, in the forms that compile one.
    #[inline(never)]
    #[cfg_attr(
        not(all(
            feature = "codec-frame",
            any(
                all(
                    test,
                    feature = "alloc",
                    any(
                        all(feature = "codec-push", feature = "rx-push"),
                        feature = "rx-control"
                    )
                ),
                feature = "session-unicast",
                wz_group_frames
            ),
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "codec-request",
                all(feature = "codec-response", feature = "rx-response"),
                all(feature = "codec-response-final", feature = "rx-response"),
                feature = "rx-control"
            )
        )),
        allow(dead_code)
    )]
    pub(crate) fn admitted(&self, read: Result<(), CodecError>) -> Result<(), InboundParseError> {
        read.map_err(|error| self.named(InboundParseError::Codec(error)))
    }

    /// What the read refused the message for, the entry its chain refused; `None` where it
    /// refused none.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-frame",
        any(feature = "codec-push", feature = "codec-hello")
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
        if self.rules == ChainRules::Body {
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
        #[cfg(all(
            feature = "codec-frame",
            feature = "codec-push",
            feature = "storage-profile",
            any(
                feature = "alloc",
                all(
                    feature = "rx-push",
                    any(test, feature = "session-unicast", feature = "session-multicast")
                )
            ),
            any(
                test,
                all(feature = "rx-push", any(feature = "session-unicast", wz_group_frames))
            )
        ))]
        if let Some(kept) = self.push.as_mut() {
            match site.codec {
                "push" => kept.keep_push_entry(entry),
                "msg_put" => {
                    kept.keep_body_entry(entry, crate::ext_header::body_eid::PUT_ATTACHMENT)
                }
                "msg_del" => {
                    kept.keep_body_entry(entry, crate::ext_header::body_eid::DEL_ATTACHMENT)
                }
                _ => {}
            }
        }
        #[cfg(all(
            feature = "codec-frame",
            feature = "codec-response",
            feature = "rx-response",
            feature = "storage-profile",
            any(test, feature = "session-unicast", wz_group_frames)
        ))]
        if let Some(kept) = self.response.as_mut() {
            match site.codec {
                "response" => kept.keep_own_entry(entry),
                "msg_put" => {
                    kept.keep_body_entry(entry, crate::ext_header::body_eid::PUT_ATTACHMENT)
                }
                "msg_del" => {
                    kept.keep_body_entry(entry, crate::ext_header::body_eid::DEL_ATTACHMENT)
                }
                _ => {}
            }
        }
        #[cfg(all(
            feature = "codec-frame",
            feature = "codec-request",
            feature = "rx-request",
            feature = "storage-profile",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ))]
        if let Some(kept) = self.request.as_mut() {
            match site.codec {
                "request" => kept.keep_own_entry(entry),
                // A publication's body chain, kept as a Push's body's is, by the Push's keeper.
                #[cfg(all(
                    feature = "request-put-del",
                    feature = "codec-push",
                    feature = "rx-push"
                ))]
                "msg_put" => kept
                    .publication
                    .keep_body_entry(entry, crate::ext_header::body_eid::PUT_ATTACHMENT),
                #[cfg(all(
                    feature = "request-put-del",
                    feature = "codec-push",
                    feature = "rx-push"
                ))]
                "msg_del" => kept
                    .publication
                    .keep_body_entry(entry, crate::ext_header::body_eid::DEL_ATTACHMENT),
                _ => {}
            }
        }
        let _ = (site, entry);
    }

    /// One entry of a Query's chain the read showed, which occupies `bytes`: judged here, its
    /// document stating no admission, and kept where the read keeps what a Request's dispatch
    /// reads ([`Self::request`]). Out of line, as [`Self::show`] is.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-request",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ))]
    #[inline(never)]
    fn show_query(
        &mut self,
        entry: &wz_codecs::query_ext_entry::QueryExtEntryView<'a>,
        bytes: &'a [u8],
    ) -> Result<(), EntryRefused> {
        if let Some(refusal) = query_refuses(self.rules, entry, bytes) {
            self.refusal = Some(refusal);
            return Err(EntryRefused);
        }
        #[cfg(all(
            feature = "codec-frame",
            feature = "codec-request",
            feature = "rx-request",
            feature = "storage-profile",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ))]
        if let Some(kept) = self.request.as_mut() {
            kept.keep_query_entry(entry);
        }
        Ok(())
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
#[inline(always)]
const fn admission_set(rules: ChainRules, scouting: ScoutingExtRule) -> &'static AdmissionSet {
    match (rules, scouting) {
        (ChainRules::Pico, ScoutingExtRule::Refuse) => &AdmissionSet::DOCUMENT,
        (ChainRules::Pico, ScoutingExtRule::ReadPast) => &AdmissionSet {
            refuse_unknown_mandatory: false,
            refuse_reserved: false,
            refuse_unread_body: false,
            bodies: &[],
        },
        #[cfg(feature = "ext-body-rules")]
        (ChainRules::Body, ScoutingExtRule::Refuse) => &AdmissionSet {
            refuse_unknown_mandatory: true,
            refuse_reserved: true,
            refuse_unread_body: true,
            bodies: &[],
        },
        #[cfg(feature = "ext-body-rules")]
        (ChainRules::Body, ScoutingExtRule::ReadPast) => &AdmissionSet {
            refuse_unknown_mandatory: false,
            refuse_reserved: true,
            refuse_unread_body: true,
            bodies: &[],
        },
    }
}

/// What the rule refuses of `entry`, an entry of a Query's chain that occupies `bytes`. A Query
/// declares no mandatory extension, and of the bodies a reader can refuse its codec reads the
/// value, so what is left to judge is the source info.
#[cfg(all(
    feature = "codec-frame",
    feature = "codec-request",
    any(
        all(test, feature = "alloc"),
        feature = "session-unicast",
        wz_group_frames
    )
))]
fn query_refuses(
    rules: ChainRules,
    entry: &wz_codecs::query_ext_entry::QueryExtEntryView<'_>,
    bytes: &[u8],
) -> Option<ExtAdmission> {
    #[cfg(feature = "ext-body-rules")]
    if rules == ChainRules::Body {
        let query = ExtCarrier::Zenoh(super::ZenohBody::Query);
        return super::judge_entry(rules, query, super::JudgedEntry::of(entry));
    }
    let _ = rules;
    let eid = crate::ext_header::ext_eid(entry.header);
    if eid & crate::ext_header::EXT_FLAG_M != 0 {
        return Some(ExtAdmission::UnknownMandatory { eid });
    }
    if eid == crate::ext_header::body_eid::SOURCE_INFO {
        // The body after the entry's header, as the chains that state their admission read it.
        let mut body = sce_forge_runtime::codec::SceReader::new(bytes.get(1..).unwrap_or(&[]));
        let _ = wz_codecs::source_info_ext::SourceInfoExtView::read(&mut body);
        if body.failed() {
            return Some(ExtAdmission::MalformedExt { eid });
        }
    }
    None
}

/// The carrier the chain `site` is judged against by the rules of C33 past what its document says:
/// a network message's or a body's, and none for a transport or a scouting message's, whose
/// documents say the whole rule.
#[cfg(feature = "ext-body-rules")]
fn carrier_of(site: ChainSite) -> Option<ExtCarrier> {
    use super::{DeclarationKind as K, NetworkEnvelope as N, ZenohBody as Z};
    Some(match site.codec {
        "push" => ExtCarrier::Network(N::Push),
        "request" => ExtCarrier::Network(N::Request),
        "response" => ExtCarrier::Network(N::Response),
        "response_final" => ExtCarrier::Network(N::ResponseFinal),
        "interest" => ExtCarrier::Network(N::Interest),
        "declare" => ExtCarrier::Network(N::Declare),
        "oam" => ExtCarrier::Network(N::Oam),
        "undecl_subscriber" => ExtCarrier::Declaration(K::UndeclSubscriber),
        "undecl_queryable" => ExtCarrier::Declaration(K::UndeclQueryable),
        "undecl_token" => ExtCarrier::Declaration(K::UndeclToken),
        "msg_put" => ExtCarrier::Zenoh(Z::Put),
        "msg_del" => ExtCarrier::Zenoh(Z::Del),
        "reply" => ExtCarrier::Zenoh(Z::Reply),
        "err" => ExtCarrier::Zenoh(Z::Err),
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
/// message's reader is handed. These impls are the one place the hook names the codec runtime's
/// trait.
impl<'a> ChainHook<'a, ExtEntryView<'a>> for ChainAdmission<'_, 'a> {
    #[inline(always)]
    fn entry(
        &mut self,
        site: ChainSite,
        entry: &ExtEntryView<'a>,
        _bytes: &'a [u8],
    ) -> Result<(), EntryRefused> {
        self.show(site, entry)
    }

    #[inline(always)]
    fn admission(&self, _site: ChainSite) -> &'static AdmissionSet {
        self.set()
    }

    #[inline(always)]
    fn refused(&mut self, _site: ChainSite, refused: RefusedEntry) {
        self.refuse(refused);
    }
}

/// The hook shown a Query's chain, whose entries are the Query's own form of an extension.
#[cfg(all(
    feature = "codec-frame",
    feature = "codec-request",
    any(
        all(test, feature = "alloc"),
        feature = "session-unicast",
        wz_group_frames
    )
))]
impl<'a> ChainHook<'a, wz_codecs::query_ext_entry::QueryExtEntryView<'a>>
    for ChainAdmission<'_, 'a>
{
    #[inline(always)]
    fn entry(
        &mut self,
        _site: ChainSite,
        entry: &wz_codecs::query_ext_entry::QueryExtEntryView<'a>,
        bytes: &'a [u8],
    ) -> Result<(), EntryRefused> {
        self.show_query(entry, bytes)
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
            ChainRules::Pico,
            #[cfg(feature = "ext-body-rules")]
            ChainRules::Body,
        ]
    }

    /// The set the hook hands a read is the one its rules and its scouting rule name, and each is
    /// the set of the documents by that name, its body rules left to this hook. Turned red by a
    /// hook that answers one set whatever its rules, or by a document whose set refuses otherwise.
    #[test]
    fn the_hook_hands_the_set_its_rules_choose() {
        let chosen = |rules, scouting| *admission_set(rules, scouting);
        assert_eq!(
            chosen(ChainRules::Pico, ScoutingExtRule::Refuse),
            AdmissionSet::DOCUMENT
        );
        #[cfg(feature = "codec-keep-alive")]
        {
            use wz_codecs::transport_keep_alive::{ADMISSION_PICO, ADMISSION_STRICT};
            assert_eq!(
                chosen(ChainRules::Pico, ScoutingExtRule::Refuse),
                ADMISSION_PICO
            );
            #[cfg(feature = "ext-body-rules")]
            assert_eq!(
                chosen(ChainRules::Body, ScoutingExtRule::Refuse),
                ADMISSION_STRICT
            );
            #[cfg(not(feature = "ext-body-rules"))]
            let _ = ADMISSION_STRICT;
        }
        #[cfg(feature = "codec-hello")]
        {
            use wz_codecs::scouting_hello::{ADMISSION_READ_PAST, ADMISSION_STRICT_READ_PAST};
            let past = ScoutingExtRule::ReadPast;
            assert_eq!(chosen(ChainRules::Pico, past), ADMISSION_READ_PAST);
            #[cfg(feature = "ext-body-rules")]
            assert_eq!(chosen(ChainRules::Body, past), ADMISSION_STRICT_READ_PAST);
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
                    .read_frame(|reader| View::read_with(reader, &mut wz_codecs::Observer));
                for &rules in every_rules() {
                    let mut hook = ChainAdmission::new(rules, $own);
                    let mut view = View::default();
                    let read = View::decode_with(&mut SceCursor::new(&wire), &mut view, &mut hook);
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
    /// other mandatory mark of it, or by a hook that hands a read a set its rules do not name.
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
        let read = DeclareView::decode_with(
            &mut sce_forge_runtime::codec::SceCursor::new(&wire),
            &mut view,
            &mut hook,
        );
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
                let read = ScoutingHelloView::decode_with(
                    &mut sce_forge_runtime::codec::SceCursor::new(&wire),
                    &mut view,
                    &mut hook,
                );
                assert_eq!(read.is_ok(), taken, "{rules:?} {rule:?}");
            }
        }
    }
}
