// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The judgement of what a link sends by the session's traffic policy
//! (`CoopConfig::traffic_policy`): each link is given its own chain of the policy's egress rules
//! when it is made, as its gate (`SessionLinkActions::set_egress_gate`), which the link's sends
//! ask before anything leaves, its replays and the sends written from their parts included. The
//! chain is the link's, so a rate limit's last admitted instant is the link's, as upstream's
//! downsampler is made for each transport
//! (`zenoh/src/net/routing/interceptor/downsampling.rs` @
//! `Box::new(DownsamplingInterceptor::new(`).
//!
//! Upstream builds the egress interceptors of each transport when its face is made and asks them
//! of every message its face's sender sends
//! (`zenoh/src/net/primitives/mux.rs` @
//! `pub(crate) fn new(handler: TransportUnicast, interceptor: InterceptorsChain) -> Mux {`); here
//! the chain reads the link's peer as the ingress rules read a face's (`super::ingress`), as it
//! stands when the message leaves. A group is given no gate, as upstream installs no interceptor on
//! a multicast transport, unless the session governs its groups (`govern-multicast`): then each send
//! of the group asks a chain of the group's own (`group_verdict`), the group's link its subject.

use super::ingress::PeerContext;
use super::*;
use alloc::boxed::Box;
use alloc::string::String;
use core::time::Duration;
use wz_router_core::interceptor::{InterceptorChain, InterceptorFlow, JudgedFacts};
use wz_runtime_core::TimeSource;
use wz_session_core::judged::JudgedKey;
use wz_session_core::session_actions::{EgressAsk, EgressGate, EgressVerdict};

/// The gate a link of a session whose policy is `policy` is given when it is made: a chain of
/// the policy's egress rules of its own, which the link's sends ask; none where no rule judges
/// what a link sends, so its sends ask nothing.
pub(super) fn gate<C: ClockSource + 'static, D: ?Sized + DynSink>(
    policy: &SessionTrafficPolicy,
) -> Option<EgressGate<LinkRuntime<C, D>, CoopTime<C>>> {
    let chain = policy.build_chain(InterceptorFlow::Egress);
    if chain.is_empty() {
        return None;
    }
    Some(Box::new(
        move |facts: &JudgedFacts<'_>, actions: &LinkActions<C, D>, ask: EgressAsk| {
            verdict(&chain, facts, actions, ask)
        },
    ))
}

/// What the rules `chain` answer of the message of `facts`, which the link of `actions` sends,
/// asked as `ask` says: refused where a rule refuses it, asked whole; else admitted, with the QoS
/// the overwrite rules give it where they change it (`access-qos-overwrite`). The link hands the
/// key as the literal its own declarations name (`SessionLinkActions`'s gate resolves it before
/// it asks); a key it could not resolve is handed as none, which the access control denies as
/// upstream's egress denies a key its face's mappings do not hold.
fn verdict<C: ClockSource + 'static, D: ?Sized + DynSink>(
    chain: &InterceptorChain,
    facts: &JudgedFacts<'_>,
    actions: &LinkActions<C, D>,
    ask: EgressAsk,
) -> EgressVerdict {
    let now = Duration::from_micros(actions.core.clock.now_monotonic_us());
    judge(chain, facts, actions, now, ask)
}

/// What the egress rules of the group `peer` governs answer of the message of `facts` the group
/// is about to send at `now_us` on the group's clock: admitted where no rule judges what the
/// session sends, else as a link's gate answers (`verdict`), the message handed with the key it
/// names as a literal.
#[cfg(feature = "access-acl-multicast")]
pub(super) fn group_verdict(
    peer: &super::ingress::GroupPeer,
    facts: &JudgedFacts<'_>,
    now_us: u64,
) -> EgressVerdict {
    match peer.egress() {
        Some(chain) => judge(
            chain,
            facts,
            peer,
            Duration::from_micros(now_us),
            EgressAsk::Admission,
        ),
        None => EgressVerdict::Admit,
    }
}

/// What the rules `chain` answer of the message of `facts` that `peer`'s face sends at `now`, asked
/// as `ask` says.
fn judge(
    chain: &InterceptorChain,
    facts: &JudgedFacts<'_>,
    peer: &dyn super::ingress::FacePeer,
    now: Duration,
    ask: EgressAsk,
) -> EgressVerdict {
    let keyexpr = match facts.key() {
        Some(JudgedKey::Wire {
            id: 0,
            suffix: Some(literal),
            ..
        }) => Some(String::from(literal)),
        _ => None,
    };
    let context = PeerContext { peer, keyexpr, now };
    if ask == EgressAsk::Admission && !chain.admit(&context, facts).is_admitted() {
        return EgressVerdict::Refuse;
    }
    #[cfg(feature = "access-qos-overwrite")]
    if let Some(qos) = chain.overwritten_qos(&context, facts) {
        return EgressVerdict::AdmitWith(qos);
    }
    EgressVerdict::Admit
}
