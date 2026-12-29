// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y846 — the socket half of the scouting RESPONDER: recv a datagram on the
//! scouting group, answer a Scout with this node's Hello, UNICAST back to the
//! asker.
//!
//! The decision is [`wz_session_core::scout_responder::answer_scout_from`] and lives
//! there, with no socket in sight; this owns the IO. That is the same split
//! `crate::scouting_glue` documents for the initiator, and it earns the same two
//! things: the gates are unit-testable without a multicast route, and the reasons
//! for NOT answering are values a caller can count rather than log lines it can
//! only read.
//!
//! (That module is named here without a link, and the omission is the point: it
//! is behind `scouting-active`, which this feature deliberately does not imply,
//! so an intra-doc link would be unresolved in exactly the build this module
//! exists for.)
//!
//! # Why a responder is not the initiator's mirror image
//!
//! `scouting_glue::drive_scouting_until_resolved` RESOLVES: it has a deadline, an
//! outcome, and a caller waiting for a locator to dial. A responder has none of
//! those. It is a service with no terminal state, so [`serve`] runs until the
//! socket dies and returns the cause, and the per-datagram
//! [`ScoutingResponder::answer_next`] exists so a test can assert one exchange
//! without racing a loop it cannot stop.
//!
//! # What it does NOT do
//!
//! It does not connect to whoever scouted it. Upstream keeps those apart too —
//! `Runtime::responder` only answers, while `autoconnect_all` is a separate task
//! that scouts and dials (zenoh `net/runtime/orchestrator.rs:1090` vs `:1112`).
//! Being findable and choosing to dial are different decisions, and folding them
//! would make a node that answers a Scout also dial every node that asked.

use std::io;
use std::net::{IpAddr, SocketAddr};

use wz_session_core::link::{LinkEvent, LostCause};
use wz_session_core::scout_responder::{
    answer_scout_from, best_reply_source, ScoutDecision, ScoutIgnored,
};
// R311y428's rule, applied to this module's own parameter types: a consumer
// reaches this crate through the wz facade (`wz::runtime_tokio::*`), which
// re-exports no `wz-session-core` path of its own, so without these the
// constructors below cannot be CALLED from there — their argument types are
// unnameable. `scouting_glue` re-exports `ScoutParams` for exactly this reason
// and the in-tree tests never hit it, because they carry a direct
// wz-session-core dev-dep the facade's consumers lack.
pub use wz_session_core::scout_responder::{ResponderIdentity, ResponderIdentityError};

use crate::{LinkDriver, UdpDriver};

/// What one turn of the responder loop did.
///
/// Every arm is REPORTED rather than merely counted, because the operator
/// question behind this subsystem is "why can nothing find me", and the answers
/// are different actions: a `WhatMismatch` means the network is looking for a
/// role this node does not have, a `SendFailed` means the reply could not leave,
/// and silence means no Scout ever arrived.
#[derive(Debug)]
pub enum ResponderStep {
    /// A Hello of `bytes` bytes went to this address.
    Answered {
        /// The asker's address — the datagram source, not the group.
        to: SocketAddr,
        /// Which of this node's sockets carried it.
        from: ReplySource,
        /// The Hello's length on the wire.
        bytes: usize,
    },
    /// The datagram produced no reply.
    Ignored {
        /// Where it came from, when the link attributed it.
        from: Option<SocketAddr>,
        /// Which gate refused it.
        why: ScoutIgnored,
    },
    /// A Scout that should have been answered arrived with no source
    /// attribution, so there is nowhere to send the Hello.
    ///
    /// Unreachable through [`UdpDriver`], which always fills
    /// [`wz_session_core::link::RxFrame::src`] — kept as a named arm rather than
    /// an `unwrap` because the field is an `Option` on the shared trait and a
    /// future link type could leave it empty. A silent drop there would look
    /// exactly like a node nobody scouted.
    SourceUnknown,
    /// The reply could not be written. Upstream logs and continues here
    /// (`orchestrator.rs:1180`), and so does [`serve`]: one unreachable asker
    /// must not stop the node answering everyone else.
    SendFailed {
        /// The asker the reply was for.
        to: SocketAddr,
        /// The socket that could not carry it. An operator reading this needs
        /// the elected source as much as the destination: a reply refused on one
        /// interface and a reply refused on all of them are different faults.
        from: ReplySource,
        /// The OS error.
        error: io::Error,
    },
    /// The socket is gone; the loop is over.
    LinkLost {
        /// Why the link reported itself lost.
        cause: LostCause,
    },
}

/// Which of this node's sockets a Hello left from.
///
/// A REPORTED value rather than a silent choice, for this module's usual reason:
/// the operator question is "why can nothing find me", and a node answering from
/// a socket the asker cannot route back to looks, from the outside, exactly like
/// a node that never answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplySource {
    /// The unicast socket [`wz_session_core::scout_responder::best_reply_source`]
    /// elected for this asker, bound at this address — upstream's
    /// `get_best_match` outcome (zenoh `net/runtime/orchestrator.rs:1167`).
    Elected(SocketAddr),
    /// No configured unicast socket could carry a reply to this asker, so the
    /// Hello left the GROUP socket the Scout arrived on.
    ///
    /// This is the whole behaviour of a responder built with
    /// [`ScoutingResponder::new`], which is given no unicast sockets at all, and
    /// it is a NAMED arm rather than a fallback branch: on a single-homed host it
    /// is indistinguishable from the elected reply, and on a multi-homed one it
    /// is the reply that leaves whichever interface the group bind happened to
    /// pick. Upstream cannot reach this state — it `unwrap`s an empty socket list
    /// (`orchestrator.rs:1167`) — so a responder that never reports anything else
    /// is answering, but not the way a multi-homed node has to.
    Group,
}

/// R3089 -- the locators of listeners that bind AFTER a responder has started answering, handed to
/// it as they bind.
///
/// A node whose listener binds in the background (`listen/timeout_ms` with
/// `listen/exit_on_failure: false`) is findable before it has bound, with no locator, and tells the
/// locator of the new listener to the next asker once it has: upstream reads the locators its
/// transport manager holds each time it answers, so a listener added later is in the next Hello.
/// The two lists are the ones a Hello carries (`ResponderIdentity::with_extra_locators`), and the
/// handle is cloned between the host that binds and the responder that answers.
#[derive(Debug, Clone, Default)]
pub struct LateLocators {
    inner: std::sync::Arc<std::sync::Mutex<LateLists>>,
}

#[derive(Debug, Default)]
struct LateLists {
    local: Vec<String>,
    remote: Vec<String>,
    /// Bumped by every [`LateLocators::add`], so a reader tells a new list from the one it holds.
    version: u64,
}

impl LateLocators {
    /// Add the locators of a listener that has just bound: `local` to the full list and `remote`
    /// to the list for an asker on another host. A locator already held is not repeated.
    pub fn add(&self, local: &[String], remote: &[String]) {
        let mut guard = self.lists();
        let lists = &mut *guard;
        for (into, from) in [(&mut lists.local, local), (&mut lists.remote, remote)] {
            for locator in from {
                if !into.contains(locator) {
                    into.push(locator.clone());
                }
            }
        }
        lists.version += 1;
    }

    /// The `(full, other-host)` lists held so far.
    pub fn snapshot(&self) -> (Vec<String>, Vec<String>) {
        let lists = self.lists();
        (lists.local.clone(), lists.remote.clone())
    }

    /// The lists and their version when something was added since `seen`.
    fn changed_since(&self, seen: u64) -> Option<(u64, Vec<String>, Vec<String>)> {
        let lists = self.lists();
        (lists.version != seen).then(|| (lists.version, lists.local.clone(), lists.remote.clone()))
    }

    fn lists(&self) -> std::sync::MutexGuard<'_, LateLists> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Where a responder reads the locators added after it started, and how far it has read.
struct LateFeed {
    /// The identity as it was made, which every refresh starts from.
    base: ResponderIdentity,
    source: LateLocators,
    seen: u64,
}

/// A node's answering half: one group socket, the unicast sockets a reply may
/// leave from, and the identity it answers with.
pub struct ScoutingResponder {
    driver: UdpDriver,
    /// Upstream's `ucast_sockets`, paired with the address each is bound to so
    /// the election reads one cached vector instead of a `local_addr()` syscall
    /// per candidate per datagram.
    reply: Vec<(UdpDriver, SocketAddr)>,
    reply_ips: Vec<IpAddr>,
    identity: ResponderIdentity,
    /// R3089 -- the locators of listeners bound after the responder started, when it was given
    /// a source of them.
    late: Option<LateFeed>,
    answered: u64,
    ignored: u64,
}

impl ScoutingResponder {
    /// Take ownership of a socket already bound and joined to the scouting
    /// group — [`UdpDriver::bind_scouting_group`] is the constructor that does
    /// all four steps consistently.
    ///
    /// The socket is taken rather than built here so the caller keeps the
    /// choice of group, interface and TTL it was configured with
    /// (`scouting/multicast/address` / `interface` / `ttl`). A responder that
    /// bound its own would answer on a group the operator did not name.
    pub fn new(driver: UdpDriver, identity: ResponderIdentity) -> Self {
        Self::with_reply_sockets(driver, identity, Vec::new())
    }

    /// R2219 — the same, plus the unicast sockets a Hello may leave FROM.
    ///
    /// The group socket answers the question of where the Scout came from; it
    /// does not answer where the reply should come from. Upstream keeps those
    /// apart and replies from a unicast socket elected per asker
    /// (`get_best_match`, zenoh `net/runtime/orchestrator.rs:1113-1134`), which
    /// on a multi-homed host is what puts the Hello on the interface nearest the
    /// asker instead of on whichever one the group bind chose.
    ///
    /// A socket whose `local_addr()` cannot be read is DROPPED rather than
    /// carried, which is upstream's own `filter(|sock| sock.local_addr().is_ok())`
    /// (`:1130`): a candidate with no address cannot be scored, and keeping it
    /// would make the election's population disagree with the sockets it can
    /// actually send from.
    ///
    /// An empty list is legal and is exactly [`Self::new`]: every reply is then
    /// reported [`ReplySource::Group`], which is a state a reader can see rather
    /// than a default that looks like a choice.
    pub fn with_reply_sockets(
        driver: UdpDriver,
        identity: ResponderIdentity,
        reply_sockets: Vec<UdpDriver>,
    ) -> Self {
        let reply: Vec<(UdpDriver, SocketAddr)> = reply_sockets
            .into_iter()
            .filter_map(|d| d.local_addr().ok().map(|addr| (d, addr)))
            .collect();
        let reply_ips = reply.iter().map(|(_, addr)| addr.ip()).collect();
        Self {
            driver,
            reply,
            reply_ips,
            identity,
            late: None,
            answered: 0,
            ignored: 0,
        }
    }

    /// R3089 -- answer with the locators of listeners bound after this responder started, as
    /// `source` is given them, in addition to the ones the identity was made with.
    #[must_use]
    pub fn with_late_locators(mut self, source: LateLocators) -> Self {
        self.late = Some(LateFeed {
            base: self.identity.clone(),
            source,
            seen: 0,
        });
        self
    }

    /// Read what was added to the late locators since the last answer, and answer with it.
    fn refresh_identity(&mut self) {
        if let Some(feed) = self.late.as_mut() {
            if let Some((version, local, remote)) = feed.source.changed_since(feed.seen) {
                feed.seen = version;
                self.identity = feed.base.with_extra_locators(&local, &remote);
            }
        }
    }

    /// The addresses a reply may be elected to leave from, in election order.
    ///
    /// Reported for the same reason the group socket's address is
    /// ([`Self::local_addr`]): an operator diagnosing an undiscoverable node
    /// needs the sockets the answer can actually use, and an empty list here is
    /// the difference between "answers from the nearest interface" and "answers
    /// from wherever the group bind landed".
    pub fn reply_sources(&self) -> Vec<SocketAddr> {
        self.reply.iter().map(|(_, addr)| *addr).collect()
    }

    /// The address the responder is listening on, for reporting.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.driver.local_addr()
    }

    /// The identity every Hello carries.
    pub fn identity(&self) -> &ResponderIdentity {
        &self.identity
    }

    /// How many Hellos this responder has sent.
    pub fn answered(&self) -> u64 {
        self.answered
    }

    /// How many datagrams it declined to answer.
    pub fn ignored(&self) -> u64 {
        self.ignored
    }

    /// Receive exactly one datagram and act on it.
    ///
    /// Awaits the socket, so it does not return until something arrives or the
    /// link is lost. A caller that needs a deadline wraps this in a timeout —
    /// the responder deliberately owns no clock, because unlike the initiator
    /// it has no window to expire.
    pub async fn answer_next(&mut self) -> ResponderStep {
        let rx = match self.driver.poll_event().await {
            LinkEvent::Rx(frame) => frame,
            LinkEvent::Lost { cause } => return ResponderStep::LinkLost { cause },
            // A multicast receiver reports `Ready` only at open; nothing was
            // received, so nothing is answered and the caller loops.
            LinkEvent::Ready => {
                return ResponderStep::Ignored {
                    from: None,
                    why: ScoutIgnored::NotAScout,
                }
            }
        };
        // R3089 -- and the locators of listeners bound since the last answer are in it.
        self.refresh_identity();
        // R3071 -- the Hello carries the locator list its asker is owed, so the asker's address
        // is read before the decision and not after it.
        match answer_scout_from(&self.identity, &rx.bytes, rx.src.map(|src| src.ip())) {
            ScoutDecision::Ignored(why) => {
                self.ignored += 1;
                ResponderStep::Ignored { from: rx.src, why }
            }
            ScoutDecision::Answer(hello) => {
                let Some(to) = rx.src else {
                    return ResponderStep::SourceUnknown;
                };
                // The election, and the ONE place the group socket is chosen: an
                // asker no configured unicast socket can reach falls to the
                // socket the Scout arrived on, and says so.
                let (socket, from) = match best_reply_source(to.ip(), &self.reply_ips) {
                    Some(index) => {
                        let (driver, addr) = &self.reply[index];
                        (driver, ReplySource::Elected(*addr))
                    }
                    None => (&self.driver, ReplySource::Group),
                };
                match socket.send_datagram_to(&hello, to).await {
                    Ok(()) => {
                        self.answered += 1;
                        ResponderStep::Answered {
                            to,
                            from,
                            bytes: hello.len(),
                        }
                    }
                    Err(error) => ResponderStep::SendFailed { to, from, error },
                }
            }
        }
    }
}

/// R2219 — bind one unicast reply socket per address in `locals`, and say which
/// addresses refused.
///
/// The pair is the return value on purpose. An address can be enumerated and
/// then be ungrabbable a moment later — the interface went down, the address was
/// released — and a helper that quietly returned the shorter list would turn a
/// multi-homed node into a single-homed one with nothing said. The caller logs
/// the refusals; the election runs on what bound.
///
/// The counterpart is [`crate::link_interfaces::multicast_interface_addresses`],
/// which produces `locals` the way upstream's `get_interfaces("auto")` does.
pub async fn bind_reply_sockets(locals: &[IpAddr]) -> (Vec<UdpDriver>, Vec<(IpAddr, io::Error)>) {
    let mut bound = Vec::new();
    let mut refused = Vec::new();
    for local in locals {
        match UdpDriver::bind_reply_unicast(*local).await {
            Ok(driver) => bound.push(driver),
            Err(error) => refused.push((*local, error)),
        }
    }
    (bound, refused)
}

/// Answer Scouts until the socket dies, reporting every turn to `observe`.
///
/// Returns the [`LostCause`] that ended it, so a caller can distinguish a closed
/// socket from an OS error rather than seeing a task end.
///
/// `observe` is a plain `FnMut` rather than a channel or a log call: the demo
/// prints, the tests count, and neither has to agree with the other about a
/// format. It is called for EVERY step including the ignored ones, because "a
/// Scout arrived and was refused" is the diagnosis an unfindable node needs and
/// it is invisible from the outside.
pub async fn serve<F>(mut responder: ScoutingResponder, mut observe: F) -> LostCause
where
    F: FnMut(&ResponderStep),
{
    loop {
        let step = responder.answer_next().await;
        observe(&step);
        if let ResponderStep::LinkLost { cause } = step {
            return cause;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    /// R3089 -- a handle shared between the host that binds and the responder that answers: what
    /// one adds the other reads, a locator is held once, and a reader that has read a version is
    /// told of nothing until the next add.
    #[test]
    fn late_locators_are_shared_deduplicated_and_versioned() {
        let host = LateLocators::default();
        let responder_side = host.clone();
        assert_eq!(responder_side.changed_since(0), None, "nothing added yet");

        host.add(&strings(&["tcp/127.0.0.1:1"]), &strings(&[]));
        host.add(
            &strings(&["tcp/127.0.0.1:1", "tcp/10.0.0.1:2"]),
            &strings(&["tcp/10.0.0.1:2"]),
        );
        let (version, local, remote) = responder_side
            .changed_since(0)
            .expect("two adds since the start");
        assert_eq!(version, 2);
        assert_eq!(local, ["tcp/127.0.0.1:1", "tcp/10.0.0.1:2"]);
        assert_eq!(remote, ["tcp/10.0.0.1:2"]);
        assert_eq!(responder_side.changed_since(version), None, "all read");
        assert_eq!(host.snapshot(), (local, remote));
    }
}
