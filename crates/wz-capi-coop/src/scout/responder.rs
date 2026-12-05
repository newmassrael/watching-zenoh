// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The answering end of scouting on the host's own sockets: a session that is found answers a
//! Scout that asks for its role with a Hello naming its zid, its role and where it is reached, as
//! zenoh's runtime answers for every role whose `scouting/multicast/listen` is on, which by
//! default is the router, the peer and the client alike
//! (`commons/zenoh-config/src/defaults.rs` @ `pub mod listen {`).
//!
//! Whether to answer and what is the session core's, and pure
//! (`wz_session_core::scout_responder::answer_scout_from`). This module holds the sockets the
//! answer is heard and sent on ([`ResponderSockets`]), what a Hello says a session of this engine
//! is reached at ([`advertised`]), and the thread that answers for the session's life
//! ([`Answering`]), as zenoh's runtime answers on a task of its own beside the session's. zenoh-pico
//! answers no Scout, so its ABI leaves this off.

use core::ffi::c_int;
use core::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use wz_capi_port::{EngineCallbacks, SessionDrive};
use wz_runtime_coop::ClockSource;
use wz_runtime_posix::group::MulticastSocket;
use wz_runtime_posix::multicast::{bind_responder_group, AskAddress};
use wz_session_core::scout_responder::{
    answer_scout_from, best_reply_source, ResponderIdentity, ScoutDecision,
};
use wz_session_core::WhatAmI;

use crate::{CoopEngine, CoopLinks, EngineHold};

/// The longest the answering thread waits on the group before it looks whether it is to stop: what
/// a close of the session waits for it at most.
const ANSWER_WAIT_MS: c_int = 100;

/// The bytes a datagram of the group is read into: the most one UDP datagram carries.
const DATAGRAM_BYTES: usize = 65_535;

/// The sockets a responder answers on: the one that hears the scouting group, and one bound to
/// each interface the Hello can leave by, as zenoh's runtime binds them
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `let mcast_socket = Runtime::bind_mcast_port(&addr, &ifaces, multicast_ttl).await?;`).
pub struct ResponderSockets<S> {
    group: S,
    replies: Vec<S>,
    /// The address of each reply socket's interface, in their order: what the reply to an asker
    /// is elected by.
    reply_ips: Vec<IpAddr>,
    /// Where each reply socket sends from: a datagram from one of them is this node's own.
    own: Vec<SocketAddr>,
}

impl<S: MulticastSocket> ResponderSockets<S> {
    /// The sockets of a responder of `group` on `port`, answering by the interfaces
    /// `interface` (`scouting/multicast/interface`, `None` for `auto`) names, read as a
    /// survey reads them. A group socket that cannot be bound is an error, as zenoh's open fails
    /// on it; `None` where no reply socket could be bound, as zenoh's peer then answers nobody
    /// (`if !sockets.is_empty() {`).
    pub fn open(
        group: IpAddr,
        port: u16,
        interface: Option<&str>,
    ) -> Result<Option<Self>, S::Error> {
        let interfaces = super::asked_by(interface, group, false);
        let heard = bind_responder_group::<S>(group, port, &interfaces)?;
        let mut replies = Vec::new();
        let mut reply_ips = Vec::new();
        let mut own = Vec::new();
        for local in interfaces {
            // An interface whose socket cannot be bound is left out, as zenoh's `filter_map` does.
            if let Ok(reply) = local.bind_asker::<S>(group, port) {
                own.push(SocketAddr::new(local, reply.socket.local().port()));
                reply_ips.push(local);
                replies.push(reply.socket);
            }
        }
        Ok((!replies.is_empty()).then_some(Self {
            group: heard.socket,
            replies,
            reply_ips,
            own,
        }))
    }

    /// Where the group's socket is bound.
    pub fn heard_at(&self) -> SocketAddr {
        self.group.local()
    }

    /// Wait up to `wait_ms` for a datagram on the group, then answer every one queued that is a
    /// Scout for the role of the node `identity` names, from the reply socket nearest the asker
    /// (`best_reply_source`) to the address it came from, as zenoh's responder answers; a
    /// datagram from one of this node's own reply sockets is passed over, as zenoh's is
    /// (`if local_addrs.contains(&peer) {`). `identity` is asked once a round and only when a
    /// datagram came, and `None` from it answers nothing. `false` once a read of the group
    /// failed: the socket hears nothing more.
    pub fn answer(
        &self,
        wait_ms: c_int,
        buffer: &mut [u8],
        identity: &mut dyn FnMut() -> Option<ResponderIdentity>,
    ) -> bool {
        self.group.wait_readable(wait_ms);
        let mut known: Option<Option<ResponderIdentity>> = None;
        loop {
            let (len, from) = match self.group.try_recv(buffer) {
                Ok(Some(received)) => received,
                Ok(None) => return true,
                Err(error) => {
                    wz_session_core::diag_debug!(
                        "scout: the responder's group was lost: {error:?}"
                    );
                    return false;
                }
            };
            if self.own.contains(&from) {
                continue;
            }
            let Some(datagram) = buffer.get(..len) else {
                return false;
            };
            if known.is_none() {
                known = Some(identity());
            }
            let Some(Some(node)) = known.as_ref() else {
                continue;
            };
            let ScoutDecision::Answer(hello) = answer_scout_from(node, datagram, Some(from.ip()))
            else {
                continue;
            };
            let Some(socket) =
                best_reply_source(from.ip(), &self.reply_ips).and_then(|at| self.replies.get(at))
            else {
                continue;
            };
            if let Err(error) = socket.send_to(from, &hello) {
                wz_session_core::diag_debug!("scout: a Hello did not leave: {error:?}");
            }
        }
    }
}

/// The locators a Hello names a node by, from the endpoints it listens on as bound (`listening`)
/// and the addresses of its host (`local`): the list for an asker on this host, then the one for
/// an asker beside it, as zenoh's runtime keeps the two
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `fn get_hello_locators(&self, peer: &SocketAddr) -> Vec<Locator> {`).
/// An endpoint bound to the unspecified address stands for the host's addresses
/// (`wz_host_net::link_interfaces::expand_unspecified`), the loopback ones told only to an asker
/// on the host; one bound to an address stands for itself. The configuration after `#` is not
/// told, as a locator does not carry it, and the metadata after `?` is. An endpoint whose address
/// is not an IP one (a unix socket's path) is told as it is. A locator two endpoints both stand for
/// is told once.
pub fn advertised(listening: &[String], local: &[IpAddr]) -> (Vec<String>, Vec<String>) {
    let mut on_host = Vec::new();
    let mut beside = Vec::new();
    for endpoint in listening {
        let locator = endpoint.split('#').next().unwrap_or(endpoint);
        let parts = locator.split_once('/').and_then(|(proto, rest)| {
            let (address, metadata) = match rest.split_once('?') {
                Some((address, metadata)) => (address, Some(metadata)),
                None => (rest, None),
            };
            address
                .parse::<SocketAddr>()
                .ok()
                .map(|bound| (proto, bound, metadata))
        });
        let Some((proto, bound, metadata)) = parts else {
            push_new(&mut on_host, locator.to_owned());
            push_new(&mut beside, locator.to_owned());
            continue;
        };
        for (into, exclude_loopback) in [(&mut on_host, false), (&mut beside, true)] {
            for at in
                wz_host_net::link_interfaces::expand_unspecified(bound, local, exclude_loopback)
            {
                let told = match metadata {
                    Some(metadata) => format!("{proto}/{at}?{metadata}"),
                    None => format!("{proto}/{at}"),
                };
                push_new(into, told);
            }
        }
    }
    (on_host, beside)
}

/// Add `locator` to `list` unless it holds it already.
fn push_new(list: &mut Vec<String>, locator: String) {
    if !list.contains(&locator) {
        list.push(locator);
    }
}

/// What a Hello of the session `engine` runs says of it, read now: its zid, `whatami`, and where
/// it listens ([`advertised`]), so a port bound after the answering began is told from then on, as
/// zenoh reads its transport manager's locators each time it answers. `None` once the session is
/// closed. A build that does not listen is reached at nothing, and says so.
fn hello_identity<L, C, Abi>(
    engine: &CoopEngine<L, C, Abi>,
    whatami: WhatAmI,
) -> Option<ResponderIdentity>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    if SessionDrive::is_closed(engine) {
        return None;
    }
    #[cfg(feature = "listen")]
    let listening = engine.listening();
    #[cfg(not(feature = "listen"))]
    let listening: Vec<String> = Vec::new();
    let local = if listening.is_empty() {
        Vec::new()
    } else {
        wz_host_net::link_interfaces::local_addresses().unwrap_or_default()
    };
    let (on_host, beside) = advertised(&listening, &local);
    let zid = SessionDrive::zid(engine);
    ResponderIdentity::try_new(whatami, wire_zid(&zid).to_vec(), on_host)
        .ok()
        .map(|identity| identity.with_noloopback_locators(beside))
}

/// `zid` up to its last non-zero byte, as zenoh writes an id.
fn wire_zid(zid: &[u8; 16]) -> &[u8] {
    zid.iter()
        .rposition(|byte| *byte != 0)
        .and_then(|last| zid.get(..=last))
        .unwrap_or(zid)
}

/// A session's responder answering on a thread of its own until it is dropped, or until the
/// session it answers for is closed.
pub struct Answering {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Answering {
    /// Answer on `sockets` for the session `engine` holds, as a node of role `whatami`, on a
    /// thread of its own, as zenoh's runtime answers on a task beside the session's. The thread
    /// holds the engine and lets it go when it ends: at the drop of this value, or within
    /// `ANSWER_WAIT_MS` of the session's close. An error is the system's refusal of a thread.
    pub fn start<S, L, C, Abi>(
        sockets: ResponderSockets<S>,
        whatami: WhatAmI,
        engine: EngineHold<CoopEngine<L, C, Abi>>,
    ) -> std::io::Result<Self>
    where
        S: MulticastSocket + Send + 'static,
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
        EngineHold<CoopEngine<L, C, Abi>>: Send,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name(String::from("wz-scout-responder"))
            .spawn(move || {
                let mut buffer = vec![0u8; DATAGRAM_BYTES];
                let mut identity = || hello_identity(&engine, whatami);
                while !stopped.load(Ordering::Acquire) && !SessionDrive::is_closed(&*engine) {
                    if !sockets.answer(ANSWER_WAIT_MS, &mut buffer, &mut identity) {
                        break;
                    }
                }
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }

    /// Whether the thread still answers.
    pub fn is_answering(&self) -> bool {
        self.thread
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
    }
}

impl Drop for Answering {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(all(test, unix))]
mod tests;
