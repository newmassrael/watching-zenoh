// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The judgement of what a face's peer sends by the session's access-control policy
//! (`CoopConfig::access_control`), asked by the one receive walk of each record before it is
//! handed out (`wz_session_core::driver_loop::EventSink::admit`).
//!
//! Upstream asks the ingress interceptor of the transport a message arrived on
//! (`zenoh/src/net/routing/dispatcher/face.rs` @ `pub(crate) in_interceptors: Option<Arc<ArcSwapOption<InterceptorsChain>>>,`);
//! here the session holds one chain, which reads the face per record: its peer's zid and the name
//! it authenticated as, its link's subject, and the record's key resolved over the face's aliases,
//! as the tokio session's context reads them. A group's member is judged by no rule, as upstream
//! installs no access control on a multicast transport
//! (`zenoh/src/net/routing/interceptor/access_control.rs` @
//! `fn new_peer_multicast(&self, _transport: &TransportMulticast) -> Option<IngressInterceptor> {`).

use super::*;
use alloc::string::String;
use core::time::Duration;
use wz_router_core::interceptor::{
    AclPolicy, InterceptorChain, InterceptorConfig, InterceptorContext, InterceptorFlow,
    JudgedFacts, Zid,
};
use wz_runtime_core::TimeSource;
use wz_session_core::driver_loop::Admission;
use wz_session_core::link::LinkSubject;

/// The session's rules of `policy` in the direction `flow`: the access control's alone, whatever
/// else the interceptor crate carries in the build, and none for no policy.
pub(super) fn chain_of(policy: Option<&AclPolicy>, flow: InterceptorFlow) -> InterceptorChain {
    match policy {
        Some(policy) => InterceptorConfig::default()
            .with_acl(policy.clone())
            .build_chain(flow),
        None => InterceptorChain::new(),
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
        self.with_link_subject(|subject| read(subject));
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

/// What the session's ingress rules `chain` answer of the record of face `face` whose facts are
/// `facts`, sent by `peer`: its key read under `core`, the session's state its lock holds.
pub(super) fn admission<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    chain: &InterceptorChain,
    core: &mut Core<L, C, Abi>,
    face: HeldFace,
    facts: &JudgedFacts<'_>,
    peer: &dyn FacePeer,
) -> Admission {
    let keyexpr = core.hand().governed_key(face, facts);
    let now = Duration::from_micros(core.engine.session_time.now_monotonic_us());
    let context = PeerContext { peer, keyexpr, now };
    if chain.admit(&context, facts).is_admitted() {
        Admission::Deliver
    } else {
        Admission::Drop
    }
}
