// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's autoconnect on the host's own sockets: for the session's life it scouts for the
//! roles `scouting/multicast/autoconnect` names and opens a face to each node that answers and is
//! admitted, as zenoh's runtime does for a peer (`zenoh/src/net/runtime/orchestrator.rs` @
//! `async fn autoconnect_all(`). The scout is the survey's (`super::survey_until`), asking again
//! with the period doubling to its most; whom to connect to is the caller's to say (an ABI reads it
//! from its plan); the face is the engine's own beside the dial role's
//! (`Session::attach_face`), so the node is reached as one the session dialled. The answering
//! end is the session's own read (`crate::scout_answer`). zenoh-pico connects to no node it
//! scouts, so its ABI leaves this off.

use core::time::Duration;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use wz_capi_port::{EngineCallbacks, ScoutAsk, SessionDrive};
use wz_host_sync::std_thread::{self, StdThread};
use wz_host_sync::ThreadRole;
use wz_platform::caller_span::CallerSpan;
use wz_runtime_coop::faces::NodeZid;
use wz_runtime_coop::ClockSource;
use wz_runtime_posix::group::MulticastSocket;
use wz_runtime_posix::scouting::ReadableAmong;
use wz_session_core::credential_identity::{canonical_zid, zid_from_wire};
use wz_session_core::policy::MulticastLoopback;
use wz_session_core::scouting_host::ScoutedHello;

use super::{survey_until, AskSockets, OfLocator, DATAGRAM_BYTES};
use crate::{CoopLinks, EngineHold, Session};

/// The threads that scout for the nodes a session connects to.
static SCOUT: ThreadRole = ThreadRole::new("zext-scout");

/// How often, in milliseconds, a dial under way is looked at for its peer having come up.
const DIAL_LOOK_MS: u32 = 10;

/// What the autoconnect's ask sockets are opened with ([`AskSockets`]), held for the session's
/// life.
#[derive(Clone, Debug)]
pub struct AutoconnectSockets {
    /// `scouting/multicast/interface`, `None` for `auto`.
    pub interface: Option<String>,
    /// `scouting/multicast/ttl`, `None` for the system's.
    pub ttl: Option<u32>,
    /// The session's `multicast-loopback` policy.
    pub loopback: MulticastLoopback,
}

/// A session's autoconnect running on a thread of its own until it is dropped, or until the
/// session it connects for is closed.
pub struct Connecting {
    stop: Arc<AtomicBool>,
    /// Set once the first node found is reached: what a peer's open waits for in its start window.
    reached: Arc<AtomicBool>,
    thread: Option<StdThread>,
}

impl Connecting {
    /// Scout as `ask` says, its Scouts leaving by `sockets`, for the session `engine` holds, on
    /// the host's sockets `S` and the clock `clock`, on a thread of its own, and open a face to
    /// each node that answers that `admit` admits and the session does not reach yet: by the first
    /// of its locators the face comes up on within `open_wait`, each tried in turn, as zenoh's
    /// `connect_peer` tries them (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `pub async fn connect_peer(&self, zid: &ZenohIdProto, locators: &[Locator]) -> bool {`). A
    /// node the session reaches already is passed over, as zenoh's is. `ask.budget_ms` is the
    /// survey's, which a session's autoconnect states as none (`u64::MAX`). The thread holds the
    /// engine and lets it go when it ends: at the drop of this value, or within
    /// `super::STOP_LOOK_MS` of the session's close. An error is the system's refusal of a thread.
    pub fn start<S, K, L, C, Abi>(
        clock: K,
        ask: ScoutAsk,
        sockets: AutoconnectSockets,
        admit: impl Fn(&ScoutedHello) -> bool + Send + 'static,
        open_wait: Duration,
        engine: EngineHold<Session<L, C, Abi>>,
    ) -> std::io::Result<Self>
    where
        S: MulticastSocket + ReadableAmong + 'static,
        K: ClockSource + Send + 'static,
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
        EngineHold<Session<L, C, Abi>>: Send,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let reached = Arc::new(AtomicBool::new(false));
        let reaching = Arc::clone(&reached);
        // In the span current where the scouting is started, as upstream's orchestrator scouts
        // in a task spawned from the open's span.
        let caller = CallerSpan::current();
        let thread = std_thread::spawn(&SCOUT, move || {
            caller.in_scope(|| {
                let mut buffer = vec![0u8; DATAGRAM_BYTES];
                let stop_now =
                    || stopped.load(Ordering::Acquire) || SessionDrive::is_closed(&*engine);
                survey_until::<S, K>(
                    &clock,
                    ask,
                    AskSockets {
                        interface: sockets.interface.as_deref(),
                        of_locator: OfLocator::NO,
                        ttl: sockets.ttl,
                        loopback: sockets.loopback,
                    },
                    &mut buffer,
                    |askers| {
                        #[cfg(feature = "scout-answer")]
                        engine.answer_none_from(askers);
                        #[cfg(not(feature = "scout-answer"))]
                        let _ = askers;
                    },
                    |hello| {
                        let dials = EngineDials {
                            engine: &engine,
                            clock: &clock,
                        };
                        if connect_admitted(&dials, hello, &admit, open_wait, &stop_now) {
                            reaching.store(true, Ordering::Release);
                        }
                        true
                    },
                    &stop_now,
                );
                // The sockets it asked by are closed: a Scout from their addresses is another's.
                #[cfg(feature = "scout-answer")]
                engine.answer_none_from(&[]);
            })
        })?;
        Ok(Self {
            stop,
            reached,
            thread: Some(thread),
        })
    }

    /// Whether a node the scouting found has been reached, by a face this autoconnect opened or
    /// one the session held already: the start condition zenoh's peer waits for when it was told
    /// no endpoint to dial.
    pub fn has_reached(&self) -> bool {
        self.reached.load(Ordering::Acquire)
    }

    /// Whether the thread still scouts.
    pub fn is_connecting(&self) -> bool {
        self.thread
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
    }
}

impl Drop for Connecting {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What a dial of the autoconnect reads and waits by: the session it opens a face of, and the
/// host's clock and rest, so the wait for a node to come up is counted on the clock the survey
/// runs on.
pub(super) trait DialHost {
    /// Open a face of the session to `locator`, for the node `node` names where it names one: the
    /// number of the dial, `None` where the session took none.
    fn attach(&self, locator: &str, node: Option<NodeZid>) -> Option<u64>;
    /// Whether the dial `dial` has come to no end yet: its node not reached, nor its link lost.
    fn under_way(&self, dial: u64) -> bool;
    /// Whether a dial at `locator` would give the session a link to the node `zid` it holds none of
    /// and dials none of itself.
    fn wants(&self, zid: &[u8], locator: &str) -> bool;
    /// Whether the session holds an established peer of zid `zid`.
    fn reaches(&self, zid: &[u8]) -> bool;
    /// The host's clock, in microseconds.
    fn now_us(&self) -> u64;
    /// Let `ms` milliseconds of the host's clock pass.
    fn rest(&self, ms: u32);
}

/// The autoconnect's dials on the host: `engine`'s session over the survey's `clock`, resting on
/// the survey's own thread.
pub(super) struct EngineDials<'a, K, L, C, Abi>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    pub(super) engine: &'a Session<L, C, Abi>,
    pub(super) clock: &'a K,
}

impl<K, L, C, Abi> DialHost for EngineDials<'_, K, L, C, Abi>
where
    K: ClockSource,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    fn attach(&self, locator: &str, node: Option<NodeZid>) -> Option<u64> {
        match node {
            Some(node) => self.engine.attach_face_for(locator, node),
            None => self.engine.attach_face(locator),
        }
        .ok()
    }

    fn under_way(&self, dial: u64) -> bool {
        self.engine.dial_under_way(dial)
    }

    fn wants(&self, zid: &[u8], locator: &str) -> bool {
        self.engine.wants_link(zid, locator)
    }

    fn reaches(&self, zid: &[u8]) -> bool {
        let mut found = false;
        wz_capi_port::each_peer(self.engine, |peer| {
            found |= canonical_zid(peer.zid.as_slice()) == canonical_zid(zid);
        });
        found
    }

    fn now_us(&self) -> u64 {
        self.clock.now_us()
    }

    fn rest(&self, ms: u32) {
        wz_host_sync::sleep_ms(u64::from(ms));
    }
}

/// [`connect`] to the node `hello` names where `admit` admits it. A node it refuses is not
/// dialled, and is not reached by this autoconnect even where the session holds it.
pub(super) fn connect_admitted(
    host: &impl DialHost,
    hello: &ScoutedHello,
    admit: &impl Fn(&ScoutedHello) -> bool,
    open_wait: Duration,
    stop: &dyn Fn() -> bool,
) -> bool {
    admit(hello) && connect(host, hello, open_wait, stop)
}

/// Open a face of `host`'s session to the node `hello` names, unless the session reaches it
/// already or the Hello names no locator, which zenoh passes over too (`if hello.locators.is_empty() {`).
/// Each locator that would give the session a link to the node it holds none of is dialled in
/// turn, waited for until its dial ends or `open_wait` of the host's clock passed: the first that
/// reaches the node, and, in a session that holds more than one link to a peer, one for each pair of
/// priorities and reliability after it (`Session::wants_link`). A dial the session refuses is
/// passed over at once, and a stop ends the walk. Whether the session reaches the node once it
/// returns.
pub(super) fn connect(
    host: &impl DialHost,
    hello: &ScoutedHello,
    open_wait: Duration,
    stop: &dyn Fn() -> bool,
) -> bool {
    let zid = hello.zid.as_slice();
    if host.reaches(zid) {
        return true;
    }
    if hello.locators.is_empty() {
        return false;
    }
    let wait_us = u64::try_from(open_wait.as_micros()).unwrap_or(u64::MAX);
    // Each dial is for the node that answered, so a locator another node answers at brings up no
    // face, as upstream's dial of a scouted node (`open_transport_unicast_with_zid`).
    let node = zid_from_wire(zid);
    for locator in &hello.locators {
        if !host.wants(zid, locator) {
            continue;
        }
        let Some(dial) = host.attach(locator, node) else {
            continue;
        };
        let deadline_us = host.now_us().saturating_add(wait_us);
        while host.now_us() < deadline_us && host.under_way(dial) {
            if stop() {
                return host.reaches(zid);
            }
            host.rest(DIAL_LOOK_MS);
        }
    }
    host.reaches(zid)
}

#[cfg(test)]
mod tests;
