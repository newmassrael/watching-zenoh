// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The judgement of what a face's peer sends by the session's traffic policy
//! (`CoopConfig::traffic_policy`), asked by the one receive walk of each record before it is
//! handed out (`wz_session_core::driver_loop::EventSink::admit`).
//!
//! Upstream asks the ingress interceptors of the transport a message arrived on
//! (`zenoh/src/net/routing/dispatcher/face.rs` @ `pub(crate) in_interceptors: Option<Arc<ArcSwapOption<InterceptorsChain>>>,`),
//! made for each transport by each factory in a fixed order, downsampling first
//! (`zenoh/src/net/routing/interceptor/mod.rs` @
//! `res.extend(downsampling_interceptor_factories(config.downsampling())?);`). Here the rules that
//! keep nothing between two messages (the access control, the size limits) are one chain for the
//! session, which reads the face per record: its peer's zid and the name it authenticated as, its
//! link's subject, and the record's key resolved over the face's aliases, as the tokio session's
//! context reads them. The rate limits keep the instant each rule last admitted, which upstream
//! keeps per transport
//! (`zenoh/src/net/routing/interceptor/downsampling.rs` @
//! `pub latest_message_timestamp: Mutex<std::time::Instant>,`), so each face's link runs a chain
//! of them of its own, asked before the session's. A group's member is judged by no rule, as
//! upstream installs no interceptor on a multicast transport
//! (`zenoh/src/net/routing/interceptor/access_control.rs` @
//! `fn new_peer_multicast(&self, _transport: &TransportMulticast) -> Option<IngressInterceptor> {`),
//! unless the session governs its groups (`govern-multicast`): then each member's record is judged
//! as the group's ([`GroupPeer`]), the link the group runs over its subject.

use super::*;
use alloc::string::String;
use core::time::Duration;
use wz_router_core::interceptor::{
    InterceptorChain, InterceptorContext, InterceptorFlow, JudgedFacts, Zid,
};
use wz_runtime_core::TimeSource;
use wz_session_core::driver_loop::Admission;
use wz_session_core::link::LinkSubject;

/// The session's ingress rules: one chain of the rules that keep nothing between two messages,
/// and the rate limits each face's link runs a chain of its own of.
pub(super) struct IngressRules {
    /// The session's chain, asked of every face's records.
    session: InterceptorChain,
    /// The rate limits alone, which each face's chain is built of; `None` where no rule limits
    /// what a face's peer sends, so no face keeps a chain.
    #[cfg(feature = "access-downsampling")]
    rate: Option<SessionTrafficPolicy>,
}

impl IngressRules {
    /// The ingress rules of the session's traffic policy `policy`, none for no policy.
    pub(super) fn of(policy: Option<&SessionTrafficPolicy>) -> Self {
        let Some(policy) = policy else {
            return Self {
                session: InterceptorChain::new(),
                #[cfg(feature = "access-downsampling")]
                rate: None,
            };
        };
        #[cfg_attr(not(feature = "access-downsampling"), allow(unused_mut))]
        let mut session = policy.clone();
        #[cfg(feature = "access-downsampling")]
        let rate = SessionTrafficPolicy::default()
            .with_downsampling(core::mem::take(&mut session.downsampling));
        Self {
            session: session.build_chain(InterceptorFlow::Ingress),
            #[cfg(feature = "access-downsampling")]
            rate: (!rate.build_chain(InterceptorFlow::Ingress).is_empty()).then_some(rate),
        }
    }

    /// Whether no rule judges what a face's peer sends, so its records are handed unasked.
    pub(super) fn is_empty(&self) -> bool {
        #[cfg(feature = "access-downsampling")]
        if self.rate.is_some() {
            return false;
        }
        self.session.is_empty()
    }

    /// Whether the rate limits of face `face`'s link admit the record of `facts`, read in
    /// `context`: the face's own chain, made on its first ask. A face the session no longer
    /// holds limits nothing; its records are handed nowhere anyway.
    #[cfg(feature = "access-downsampling")]
    fn rate_admits<
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    >(
        &self,
        core: &mut EngineState<L, C, Abi>,
        face: HeldFace,
        context: &PeerContext<'_>,
        facts: &JudgedFacts<'_>,
    ) -> bool {
        let Some(rate) = &self.rate else {
            return true;
        };
        if let Some(kept) = context.peer.ingress_rate() {
            return kept
                .get_or_init(|| rate.build_chain(InterceptorFlow::Ingress))
                .admit(context, facts)
                .is_admitted();
        }
        // The record is the face's own, handed by the step of its link under the session's lock,
        // so the place still holds that face.
        let Some(at) = core
            .engine
            .transport
            .links
            .face_mut(&mut core.faces, face.at())
        else {
            return true;
        };
        at.up
            .ingress_rate
            .get_or_insert_with(|| rate.build_chain(InterceptorFlow::Ingress))
            .admit(context, facts)
            .is_admitted()
    }
}

/// What the session's rules read of a face's peer, in either direction.
pub(crate) trait FacePeer {
    /// The peer's zid, `None` for a peer that named none or one that is no zid.
    fn peer_zid_routing(&self) -> Option<Zid>;

    /// The name the peer authenticated as, `None` for none.
    fn peer_username(&self) -> Option<String>;

    /// The subject of the face's link, lent to `read`.
    fn lend_link_subject(&self, read: &mut dyn FnMut(Option<&LinkSubject>));

    /// The chain of rate limits the face's records are held to, where the face keeps it itself: a
    /// governed group's, one for all its members. `None`, the provided answer, for a link's, which
    /// the link's face keeps.
    #[cfg(feature = "access-downsampling")]
    fn ingress_rate(&self) -> Option<&core::cell::OnceCell<InterceptorChain>> {
        None
    }
}

/// A group the session governs (`govern-multicast`) as its rules read each of its members: no zid,
/// since a member's is the one its JOIN states and no handshake checks, so a rule naming one would
/// judge by a claim; no name it authenticated as; the link the group runs over as the subject; and
/// one chain of rate limits for the whole group, as upstream's group transport is one face and
/// keeps nothing per member, and a limit per member would be one its sender chooses. Made at each
/// join of the group, as each link makes its own subject and its own egress chain.
#[cfg(feature = "access-acl-multicast")]
pub(super) struct GroupPeer {
    subject: LinkSubject,
    #[cfg(feature = "access-downsampling")]
    rate: core::cell::OnceCell<InterceptorChain>,
    /// The chain of the egress rules every send of the group asks (`super::egress::group_verdict`),
    /// the group's own as a link's gate is the link's; `None` where no rule judges what the session
    /// sends.
    egress: Option<InterceptorChain>,
}

#[cfg(feature = "access-acl-multicast")]
impl GroupPeer {
    /// The group a join over `transport` of the group `locator` names: a UDP group on the NIC its
    /// `#iface=` names (`group_subject`); a raw Ethernet group, which no link kind names, on a link
    /// its rules read as undetermined (`LinkSubject::UNKNOWN`), so a rule narrowed by protocol or
    /// NIC holds it as one it cannot tell, and NICs past `interfaces`, the runtime's bounds, as
    /// not told. Its sends are judged by the egress rules of `policy`, the policy a link of the
    /// session judges its own by.
    pub(super) fn of<T: wz_runtime_coop::group_transport::GroupTransport + ?Sized>(
        transport: &T,
        locator: &wz_session_core::group_locator::GroupLocator,
        interfaces: wz_session_core::link::InterfaceBounds,
        policy: Option<&SessionTrafficPolicy>,
    ) -> Self {
        let subject = match locator.udp() {
            Some(udp) => wz_runtime_coop::group_transport::group_subject(
                transport,
                wz_session_core::link::LinkKind::Udp,
                udp.iface(),
                interfaces,
            ),
            None => LinkSubject::UNKNOWN,
        };
        Self {
            subject,
            #[cfg(feature = "access-downsampling")]
            rate: core::cell::OnceCell::new(),
            egress: policy
                .map(|policy| policy.build_chain(InterceptorFlow::Egress))
                .filter(|chain| !chain.is_empty()),
        }
    }

    /// The chain of the egress rules the group's sends ask, `None` where none judges them.
    pub(super) fn egress(&self) -> Option<&InterceptorChain> {
        self.egress.as_ref()
    }

    /// The link the group runs over as the rules read it: what the session's router judges the
    /// group by once it holds it (`Session::route_groups`).
    #[cfg(feature = "router")]
    pub(super) fn link_subject(&self) -> &LinkSubject {
        &self.subject
    }
}

#[cfg(feature = "access-acl-multicast")]
impl FacePeer for GroupPeer {
    fn peer_zid_routing(&self) -> Option<Zid> {
        None
    }

    fn peer_username(&self) -> Option<String> {
        None
    }

    fn lend_link_subject(&self, read: &mut dyn FnMut(Option<&LinkSubject>)) {
        read(Some(&self.subject));
    }

    #[cfg(feature = "access-downsampling")]
    fn ingress_rate(&self) -> Option<&core::cell::OnceCell<InterceptorChain>> {
        Some(&self.rate)
    }
}

impl<C: ClockSource + 'static, D: ?Sized + DynSink> FacePeer for LinkActions<C, D> {
    // The zid is the peer's own bytes: one that is not a zid (empty, all zeros) names no peer, so
    // a rule naming a peer does not govern the face and a rule naming none still does.
    fn peer_zid_routing(&self) -> Option<Zid> {
        self.peer_zid().and_then(|bytes| Zid::try_from(bytes).ok())
    }

    fn peer_username(&self) -> Option<String> {
        #[cfg(any(feature = "auth-usrpwd", feature = "auth-pubkey"))]
        {
            self.peer_auth_id()
                .and_then(|id| id.acl_username().map(str::to_owned))
        }
        // No handshake of the build authenticates a name.
        #[cfg(not(any(feature = "auth-usrpwd", feature = "auth-pubkey")))]
        {
            None
        }
    }

    fn lend_link_subject(&self, read: &mut dyn FnMut(Option<&LinkSubject>)) {
        self.with_link_subject(read);
    }
}

/// One message's context, received or sent: made for it and dropped with it, so the key it
/// answers is that message's.
pub(super) struct PeerContext<'a> {
    pub(super) peer: &'a dyn FacePeer,
    pub(super) keyexpr: Option<String>,
    pub(super) now: Duration,
}

impl InterceptorContext for PeerContext<'_> {
    fn subject(&self) -> Option<Zid> {
        self.peer.peer_zid_routing()
    }

    fn full_keyexpr(&self, _facts: &JudgedFacts<'_>) -> Option<String> {
        self.keyexpr.clone()
    }

    fn with_link_subject(&self, read: &mut dyn FnMut(Option<&LinkSubject>)) {
        self.peer.lend_link_subject(read);
    }

    fn username(&self) -> Option<String> {
        self.peer.peer_username()
    }

    fn now(&self) -> Duration {
        self.now
    }
}

/// What the session's ingress rules `rules` answer of the record of face `face` whose facts are
/// `facts`, sent by `peer`: its key read under `core`, the session's state its lock holds. The
/// face's rate limits are asked first, as upstream's factories put the downsampler first.
pub(super) fn admission<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    rules: &IngressRules,
    core: &mut EngineState<L, C, Abi>,
    face: HeldFace,
    facts: &JudgedFacts<'_>,
    peer: &dyn FacePeer,
) -> Admission {
    let keyexpr = core.hand().governed_key(face, facts);
    let now = Duration::from_micros(core.engine.session_time.now_monotonic_us());
    let context = PeerContext { peer, keyexpr, now };
    #[cfg(feature = "access-downsampling")]
    if !rules.rate_admits(core, face, &context, facts) {
        return Admission::Drop;
    }
    if !rules.session.admit(&context, facts).is_admitted() {
        return Admission::Drop;
    }
    // Handed with the QoS the overwrite rules give it, which its dispatch delivers it with.
    #[cfg(feature = "access-qos-overwrite")]
    if let Some(qos) = rules.session.overwritten_qos(&context, facts) {
        return Admission::DeliverWith(qos);
    }
    Admission::Deliver
}
