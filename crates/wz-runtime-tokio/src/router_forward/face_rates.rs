// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rate limits of the router's faces: a downsampler of each face's own for each flow, as
//! upstream makes one for each transport
//! (`zenoh/src/net/routing/interceptor/downsampling.rs` @ `Box::new(DownsamplingInterceptor::new(`),
//! so the instant a rule last admitted at is a face's and not the router's. The rest of the
//! policy judges a message from its own facts and the face's, and keeps no state of a face, so
//! the router's two shared chains hold it.
//!
//! A face's downsamplers are made at its first judged message, which is upstream's answer for a
//! transport made then: each rule's first message is due. An install makes them again, as
//! upstream's regeneration of the interceptors makes each face's chain again.

use std::collections::HashMap;

use super::FaceId;
use crate::interceptor::downsampling::DownsamplingRule;
use crate::interceptor::{
    InterceptorChain, InterceptorConfig, InterceptorContext, InterceptorFlow, InterceptorVerdict,
    JudgedFacts,
};

/// The downsamplers of one face, or of the multicast group: one chain for each flow.
struct FaceRate {
    ingress: InterceptorChain,
    egress: InterceptorChain,
}

impl FaceRate {
    /// The downsamplers `rules` make, for each flow, stamped `version`.
    fn of(rules: &[DownsamplingRule], version: u64) -> Self {
        let config = InterceptorConfig::default().with_downsampling(rules.to_vec());
        Self {
            ingress: config.build_chain_versioned(InterceptorFlow::Ingress, version),
            egress: config.build_chain_versioned(InterceptorFlow::Egress, version),
        }
    }

    fn of_flow(&self, flow: InterceptorFlow) -> &InterceptorChain {
        match flow {
            InterceptorFlow::Ingress => &self.ingress,
            InterceptorFlow::Egress => &self.egress,
        }
    }
}

/// The rules of the installed policy and the downsamplers each face made of them.
#[derive(Default)]
pub(super) struct FaceRates {
    rules: Vec<DownsamplingRule>,
    version: u64,
    faces: HashMap<FaceId, FaceRate>,
    /// The multicast group's, which a policy that governs the group limits as one transport.
    group: Option<FaceRate>,
}

impl FaceRates {
    /// Install `rules`, the policy's of `version`: every face's downsamplers are made again.
    pub(super) fn replace(&mut self, rules: Vec<DownsamplingRule>, version: u64) {
        self.rules = rules;
        self.version = version;
        self.faces.clear();
        self.group = None;
    }

    /// Whether any rule is installed.
    pub(super) fn limits(&self) -> bool {
        !self.rules.is_empty()
    }

    /// Whether the downsamplers of the face `id` admit the message of `facts` on `flow`.
    pub(super) fn admit(
        &mut self,
        id: FaceId,
        flow: InterceptorFlow,
        ctx: &dyn InterceptorContext,
        facts: &JudgedFacts<'_>,
    ) -> InterceptorVerdict {
        if self.rules.is_empty() {
            return InterceptorVerdict::Admit;
        }
        let Self {
            rules,
            version,
            faces,
            ..
        } = self;
        faces
            .entry(id)
            .or_insert_with(|| FaceRate::of(rules, *version))
            .of_flow(flow)
            .admit(ctx, facts)
    }

    /// Whether the group's downsamplers admit the message of `facts` on `flow`.
    #[cfg(all(feature = "router-multicast-faces", feature = "access-acl-multicast"))]
    pub(super) fn admit_group(
        &mut self,
        flow: InterceptorFlow,
        ctx: &dyn InterceptorContext,
        facts: &JudgedFacts<'_>,
    ) -> InterceptorVerdict {
        if self.rules.is_empty() {
            return InterceptorVerdict::Admit;
        }
        let Self {
            rules,
            version,
            group,
            ..
        } = self;
        group
            .get_or_insert_with(|| FaceRate::of(rules, *version))
            .of_flow(flow)
            .admit(ctx, facts)
    }

    /// Let go of the face `id`'s downsamplers with the face: a `FaceId` is reusable, and a
    /// face that takes it is a transport of its own.
    pub(super) fn forget(&mut self, id: FaceId) {
        self.faces.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interceptor::downsampling::DownsamplingMessage;
    use crate::interceptor::{InterceptorKind, Zid};
    use core::time::Duration;

    /// A context of one face whose clock reads `now`, naming every message `demo/a`.
    struct At(Duration);

    impl InterceptorContext for At {
        fn subject(&self) -> Option<Zid> {
            None
        }
        fn full_keyexpr(&self, _facts: &JudgedFacts<'_>) -> Option<String> {
            Some("demo/a".to_owned())
        }
        fn username(&self) -> Option<String> {
            None
        }
        fn now(&self) -> Duration {
            self.0
        }
    }

    /// A rule of one put a second on `demo/**`, on both flows.
    fn one_a_second() -> Vec<DownsamplingRule> {
        vec![DownsamplingRule {
            key_exprs: vec!["demo/**".to_owned()],
            min_interval: Duration::from_secs(1),
            messages: vec![DownsamplingMessage::Put],
            flows: vec![InterceptorFlow::Ingress, InterceptorFlow::Egress],
            link_protocols: Vec::new(),
            interfaces: Vec::new(),
        }]
    }

    fn put() -> wz_session_core::network_message::NetworkMessage {
        let push = wz_session_core::push_build::build_push_literal("demo/a", b"v").expect("a push");
        wz_session_core::network_message::NetworkMessage::Push(Box::new(push))
    }

    /// Two faces under one rule are each limited on their own, on each flow, and a face that
    /// takes the id of one let go of starts afresh; an install makes every face's again. The
    /// CONTROL is the second put of one face inside the interval, which is dropped. Turned red by
    /// downsamplers shared between faces (the second face's first put is dropped), or kept past
    /// `forget` or `replace`.
    #[test]
    fn each_face_is_limited_on_its_own_and_starts_afresh() {
        let message = put();
        let facts = JudgedFacts::of_message(&message, true);
        let mut rates = FaceRates::default();
        rates.replace(one_a_second(), 1);
        let now = At(Duration::from_secs(10));
        for flow in [InterceptorFlow::Ingress, InterceptorFlow::Egress] {
            let admits = |rates: &mut FaceRates, face| {
                rates.admit(FaceId(face), flow, &now, &facts).is_admitted()
            };
            assert!(admits(&mut rates, 1), "{flow:?}: face 1's first");
            assert_eq!(
                rates.admit(FaceId(1), flow, &now, &facts),
                InterceptorVerdict::Drop(InterceptorKind::Downsampling),
                "CONTROL {flow:?}: face 1's second inside the interval"
            );
            assert!(admits(&mut rates, 2), "{flow:?}: face 2's first");
        }
        rates.forget(FaceId(1));
        assert!(
            rates
                .admit(FaceId(1), InterceptorFlow::Ingress, &now, &facts)
                .is_admitted(),
            "a face that takes a forgotten id starts afresh"
        );
        rates.replace(one_a_second(), 2);
        assert!(
            rates
                .admit(FaceId(2), InterceptorFlow::Egress, &now, &facts)
                .is_admitted(),
            "an install makes every face's downsamplers again"
        );
    }

    /// With no rule installed nothing is limited and no face's downsamplers are made.
    #[test]
    fn each_face_is_unlimited_where_no_rule_is_installed() {
        let message = put();
        let facts = JudgedFacts::of_message(&message, true);
        let mut rates = FaceRates::default();
        assert!(!rates.limits());
        for _ in 0..3 {
            assert!(rates
                .admit(
                    FaceId(1),
                    InterceptorFlow::Ingress,
                    &At(Duration::ZERO),
                    &facts
                )
                .is_admitted());
        }
        assert!(rates.faces.is_empty());
    }
}
