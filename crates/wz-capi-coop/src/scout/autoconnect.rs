// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's autoconnect on the host's own sockets: for the session's life it scouts for the
//! roles `scouting/multicast/autoconnect` names and opens a face to each node that answers and is
//! admitted, as zenoh's runtime does for a peer (`zenoh/src/net/runtime/orchestrator.rs` @
//! `async fn autoconnect_all(`). The scout is the survey's (`super::survey_until`), asking again
//! with the period doubling to its most; whom to connect to is the caller's to say (an ABI reads it
//! from its plan); the face is the engine's own beside the dial role's
//! (`CoopEngine::attach_face`), so the node is reached as one the session dialled. The answering
//! end is the session's own read (`crate::scout_answer`). zenoh-pico connects to no node it
//! scouts, so its ABI leaves this off.

use core::time::Duration;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use wz_capi_port::{EngineCallbacks, ScoutAsk, SessionDrive};
use wz_platform::caller_span::CallerSpan;
use wz_runtime_coop::ClockSource;
use wz_runtime_posix::group::MulticastSocket;
use wz_runtime_posix::scouting::ReadableAmong;
use wz_session_core::credential_identity::canonical_zid;
use wz_session_core::policy::MulticastLoopback;
use wz_session_core::scouting_host::ScoutedHello;

use super::{survey_until, AskSockets};
use crate::{CoopEngine, CoopLinks, EngineHold};

/// The bytes a datagram of a survey is read into: the most one UDP datagram carries.
const DATAGRAM_BYTES: usize = 65_535;

/// How often a dial under way is looked at for its peer having come up.
const DIAL_LOOK: Duration = Duration::from_millis(10);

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
    thread: Option<std::thread::JoinHandle<()>>,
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
        engine: EngineHold<CoopEngine<L, C, Abi>>,
    ) -> std::io::Result<Self>
    where
        S: MulticastSocket + ReadableAmong + 'static,
        K: ClockSource + Send + 'static,
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
        EngineHold<CoopEngine<L, C, Abi>>: Send,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let reached = Arc::new(AtomicBool::new(false));
        let reaching = Arc::clone(&reached);
        // In the span current where the scouting is started, as upstream's orchestrator scouts
        // in a task spawned from the open's span.
        let caller = CallerSpan::current();
        let thread = std::thread::Builder::new()
            .name(String::from("wz-scout-autoconnect"))
            .spawn(move || {
                caller.in_scope(|| {
                    let mut buffer = vec![0u8; DATAGRAM_BYTES];
                    let stop_now =
                        || stopped.load(Ordering::Acquire) || SessionDrive::is_closed(&*engine);
                    survey_until::<S, K>(
                        &clock,
                        ask,
                        AskSockets {
                            interface: sockets.interface.as_deref(),
                            ttl: sockets.ttl,
                            loopback: sockets.loopback,
                        },
                        &mut buffer,
                        |hello| {
                            if admit(hello) && connect(&engine, hello, open_wait, &stop_now) {
                                reaching.store(true, Ordering::Release);
                            }
                            true
                        },
                        &stop_now,
                    );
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

/// Open a face of `engine`'s session to the node `hello` names, unless the session reaches it
/// already or the Hello names no locator, which zenoh passes over too (`if hello.locators.is_empty() {`).
/// Each locator is dialled in turn until the node is reached through one within `open_wait` of
/// its dial; a dial the session refuses is passed over at once. Whether the session reaches the
/// node once it returns.
fn connect<L, C, Abi>(
    engine: &CoopEngine<L, C, Abi>,
    hello: &ScoutedHello,
    open_wait: Duration,
    stop: &dyn Fn() -> bool,
) -> bool
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    let zid = hello.zid.as_slice();
    if reaches(engine, zid) {
        return true;
    }
    if hello.locators.is_empty() {
        return false;
    }
    for locator in &hello.locators {
        if engine.attach_face(locator).is_err() {
            continue;
        }
        let deadline = Instant::now() + open_wait;
        while Instant::now() < deadline {
            if reaches(engine, zid) {
                return true;
            }
            if stop() {
                return false;
            }
            std::thread::sleep(DIAL_LOOK);
        }
    }
    false
}

/// Whether `engine`'s session holds an established peer of zid `zid`.
fn reaches<L, C, Abi>(engine: &CoopEngine<L, C, Abi>, zid: &[u8]) -> bool
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    let mut found = false;
    wz_capi_port::each_peer(engine, |peer| {
        found |= canonical_zid(peer.zid.as_slice()) == canonical_zid(zid);
    });
    found
}
