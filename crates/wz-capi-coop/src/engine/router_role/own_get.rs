// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A get of the session's own that its router routes.
//!
//! The router picks the faces and makes each its Request with its tables read, and the session sends
//! them once the tables are let go of, by the passes its router's puts are sent by
//! (`Session::owed_legs`), within the get's own wait. What each link made of its Request is noted in
//! the ledger the get keeps of the links it asks itself (`GetSend::legs`), so its issue reads the
//! one ledger whoever built the message.

use super::own_put::OwedBy;
use super::*;

use crate::engine::room_wait::SendWait;
use core::cell::RefCell;
use wz_router_core::router_forward::{OwedMessage, OwnSends, PublishSends};
use wz_session_core::session_actions::Probed;

/// What a get its router was asked came to on the faces the router picked (`Session::route_get`).
pub(in crate::engine) struct RoutedGet {
    /// The faces whose link did not take the request, and that the get goes on without: none a face
    /// passed over, nor one whose link's gate answered it.
    pub(in crate::engine) refused: registry::LinkLegs,
    /// Whether an answer may come: someone took the request, or no link refused it.
    pub(in crate::engine) stands: bool,
    /// The faces no answer comes from, those passed over too, for `Session::let_go_of_unsent`.
    pub(in crate::engine) unsent: registry::LinkLegs,
}

/// The place of the router's face `id` in the session's table of faces, past its end for none.
fn place_of(id: RouterFaceId) -> usize {
    usize::try_from(id.0).unwrap_or(usize::MAX)
}

impl GetSend<'_> {
    /// `send`, the Request the router made of the get for the face at place `at`, sent to the link
    /// of `actions`: noted as a send of the get's own there is (`Self::sent_by`), and told unless the
    /// link had no room, which its pass waits for.
    pub(super) fn routed<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        at: usize,
        actions: &LinkActions<C, D>,
        send: impl FnOnce() -> Result<Probed, SendWireError>,
    ) -> LegSent {
        let mut no_room = false;
        let took = self.sent_by(actions, || {
            self.took(match send() {
                Ok(Probed::NoRoom) => {
                    no_room = true;
                    Err(SendWireError::NoRoom)
                }
                sent => sent.map(|_| ()),
            })
        });
        let fate = self.fate(no_room, took);
        if fate == LegFate::NoRoom {
            self.not_yet(at);
        } else {
            <Self as SendTo<C, D>>::told(self, at, took);
        }
        LegSent::of(None, fate)
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Ask `query`, the session's get `rid` names, on `keyexpr` of the router, whose leg of it
    /// the issue held (`registry::ROUTER_PLACE`): the router picks the faces, as it does for its own
    /// session, or the face of the one node a get addressed to one names
    /// (`FaceRouter::get_own`), and tells the replies and the end it routes back to the
    /// session, which hands them to the get's row (`Self::hand_routed`). Each face is sent its
    /// Request here, with no table held, and what its link made of it is noted in `send`. `None` of
    /// a query the wire cannot carry, or a session with no router: nobody was asked, and its leg ends
    /// here, which `ended` notes for the caller to hand out. A value that lies in a buffer of shared
    /// memory rides as the buffer (`FaceRouter::get_shm_own`): each face whose peer reads its
    /// protocol is sent its descriptor, any other its bytes.
    pub(in crate::engine) fn route_get(
        &self,
        rid: wz_session_core::wire_id::RequestId,
        keyexpr: &str,
        query: &wz_session_core::query_parts::QueryAsk<'_>,
        send: &GetSend<'_>,
        ended: &core::cell::Cell<Option<EndedGets>>,
    ) -> Option<RoutedGet> {
        // The router attaches the buffer's descriptor as the value: a query built with the value's
        // bytes as well would carry two, which the chain refuses.
        #[cfg(feature = "transport-shm")]
        let shm = send.shm.map(|buffer| {
            let encoding = query.parts.value.map(|(encoding, _)| encoding.to_hint());
            (buffer.clone(), encoding.unwrap_or_default())
        });
        #[cfg(feature = "transport-shm")]
        let asked = wz_session_core::query_parts::QueryParts {
            value: query.parts.value.filter(|_| shm.is_none()),
            ..query.parts
        };
        #[cfg(not(feature = "transport-shm"))]
        let asked = query.parts;
        let request = wz_session_core::wire_key::WireKey::literal(keyexpr).and_then(|key| {
            wz_session_core::request_build::build_request_query_of(
                rid,
                key,
                &asked,
                self.query_form,
            )
            .ok()
        });
        let wait = SendWait::of(false).of_an_ask();
        let asked = RefCell::new(registry::LinkLegs::NONE);
        let make = |owed: Vec<OwedMessage<CoopFace<L, C, Abi>>>, _: &mut PublishSends| {
            for request in &owed {
                let _ = asked.borrow_mut().insert(place_of(request.id));
            }
            // What a link refused it for is the get's to read (`GetSend::refused`).
            let _ = self.owed_legs(OwedBy::Get(send), owed, &wait);
        };
        let own = OwnSends {
            #[cfg(feature = "get-to-peer")]
            to: query.target_peer.as_ref().map(SessionZid::as_slice),
            #[cfg(not(feature = "get-to-peer"))]
            to: None,
            #[cfg(any(
                feature = "link-history-gate",
                feature = "replay-cache",
                feature = "ticker"
            ))]
            goes: None,
            make: Some(&make),
            apart: true,
            // A subscriber's column asks for what a node's cache kept, which one that never says it told
            // all may not have declared yet (`leave_out_the_silent`).
            unsaid: query.owner.is_some_and(|owner| owner.asks_again()),
        };
        let sends = self.router().zip(request);
        #[cfg(feature = "transport-shm")]
        let sends = sends.and_then(|(router, request)| match shm {
            Some((buffer, encoding)) => router.get_shm_own(&request, buffer, &encoding, &own).ok(),
            None => Some(router.get_own(&request, &own)),
        });
        #[cfg(not(feature = "transport-shm"))]
        let sends = sends.map(|(router, request)| router.get_own(&request, &own));
        let Some(sends) = sends else {
            if let Some(mut held) = self.live() {
                held.0.hand().end_routed_leg(rid);
                self.note_ended_gets(&mut held.0, ended);
            }
            return None;
        };
        let (asked, notes) = (asked.into_inner(), send.legs.get());
        let unsent = notes.given_back(&asked);
        let refused = unsent.less(&notes.passed());
        Some(RoutedGet {
            stands: sends.took || !notes.taken(&asked).is_empty() || refused.is_empty(),
            refused,
            unsent,
        })
    }

    /// Have the router go on without the faces `unsent` of the session's get `rid`
    /// (`FaceRouter::let_go_of_unsent`), which no answer comes from: it tells the end of a get that
    /// waits for no other.
    pub(in crate::engine) fn let_go_of_unsent(
        &self,
        rid: wz_session_core::wire_id::RequestId,
        unsent: &registry::LinkLegs,
    ) {
        if let Some(router) = self.router().filter(|_| !unsent.is_empty()) {
            router.let_go_of_unsent(rid, |face| unsent.contains(place_of(face)));
        }
    }
}
