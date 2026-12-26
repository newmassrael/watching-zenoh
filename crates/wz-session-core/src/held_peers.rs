// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The peers a host was asked to hold by their zid (`docs/session-lifecycle-intent.md`, D5, D10
//! and D15), each driven by its connection machine. The machines and what belongs to each (which
//! dial is whose, which face holds whom, which wait is still its peer's) are
//! [`crate::peer_planner`]'s; what is here is the rest a host keeps for them: the locators it knows
//! of each, the wait before each is dialled again, and the names its faces are planned under. A
//! peer is dialled for its zid, so another node that answers is refused.
//!
//! A machine is moved by what the host holds, read in one pass ([`HeldPeers::settle`]): a dial that
//! came to a link or to none, a link that is lost, a session a waited peer opened, a locator learned
//! for a peer that had none, a wait that is over. The host makes the pass before it answers what
//! stands, and from time to time while [`HeldPeers::is_at_work`].

use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;

use crate::locator::parse_any_locator;
use crate::locator_directory::{DirectoryZid, Lifetime, LocatorDirectory, LocatorSource};
use crate::peer_connection::PeerConnectionState;
use crate::peer_planner::{Block, DialEnd, PeerAction, PeerPlanner, PeerPorts};
use crate::peer_table::PeerTableRefusal;

/// The peers a host holds by their zid at most.
const PEERS: usize = 256;

/// The dials for them under way at once, with those a peer stopped wanting while they ran.
const DIALS: usize = 2 * PEERS;

/// The locators kept for them, two to a peer.
const LOCATORS: usize = 2 * PEERS;

/// Where a dial made for a peer stands ([`PeerHost::dial_stands`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialStands {
    /// Its connection or its handshake is under way.
    UnderWay,
    /// Its link is up, to the peer it was made for.
    Up,
    /// It came to no link, or its link is gone.
    Gone,
    /// Another node answered it, and no session was made.
    OtherNode,
}

/// Why no dial was begun ([`PeerHost::dial`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotDialled {
    /// The host has no place for one more face.
    NoFace,
    /// The locator was refused.
    Refused,
}

/// The sessions of the host the peers are held by.
pub trait PeerHost {
    /// The time on the host's clock, in milliseconds.
    fn now_ms(&self) -> u64;

    /// Begin a dial of `locator` for `peer`: the face its link is to stand on.
    fn dial(&self, locator: &str, peer: DirectoryZid) -> Result<u64, NotDialled>;

    /// Where the dial `face` was begun for stands.
    fn dial_stands(&self, face: u64) -> DialStands;

    /// Whether `face` has a link up to `peer`.
    fn face_reaches(&self, face: u64, peer: &DirectoryZid) -> bool;

    /// The face a link to `peer` stands on: one whose key proved the peer's zid where `proven`,
    /// or else one whose peer stated it.
    fn face_with(&self, peer: &DirectoryZid, proven: bool) -> Option<u64>;

    /// The locators the host knows `peer` by now, the first preferred.
    fn locators_of(&self, peer: &DirectoryZid) -> Vec<String>;

    /// How long a peer waits to be dialled again after `rounds` dials that came to no link.
    fn redial_wait_ms(&self, rounds: u32) -> u64;
}

/// How the planner names a face: the number it gave a dial, or one given here to a face it did not
/// dial.
type PlanId = u64;
type Planner = PeerPlanner<DirectoryZid, PlanId, PEERS, DIALS>;
type Action = PeerAction<DirectoryZid, PlanId, String>;

/// A face of the session's, as the planner names it, and the peer it is for.
#[derive(Clone, Copy)]
struct Face {
    id: PlanId,
    face: u64,
    peer: DirectoryZid,
}

/// A wait before a peer is dialled again.
#[derive(Clone, Copy)]
struct Wait {
    peer: DirectoryZid,
    generation: u64,
    due_ms: u64,
}

/// What the planner asks of the host.
struct Ports<'a> {
    own: &'a DirectoryZid,
    /// Empty until a locator of a peer's was known.
    directory: Option<&'a LocatorDirectory<LOCATORS>>,
    now_ms: u64,
    /// How many dials of each peer came to no session since it was last up.
    rounds: &'a mut Vec<(DirectoryZid, u32)>,
    /// How long a peer waits after so many.
    wait_ms: &'a dyn Fn(u32) -> u64,
}

impl PeerPorts<DirectoryZid> for Ports<'_> {
    type Target = String;

    /// The locator the peer is dialled at next: each round takes the one after the last round's,
    /// so a locator nobody answers at keeps none of the others from being dialled. The host dials
    /// no session to itself, whose zid its own graph holds.
    fn dialable(&self, peer: &DirectoryZid) -> Option<String> {
        if peer == self.own {
            return None;
        }
        let directory = self.directory?;
        let locators = || {
            directory
                .candidates(peer, self.now_ms)
                .filter(|row| parse_any_locator(row.locator()).is_ok())
        };
        let rounds = self.rounds.iter().find(|(held, _)| held == peer);
        let round = rounds.map_or(0, |(_, rounds)| *rounds as usize);
        let at = round.checked_rem(locators().count())?;
        locators().nth(at).map(|row| row.locator().into())
    }

    fn retry_wait_ms(&mut self, peer: &DirectoryZid) -> u64 {
        let at = match self.rounds.iter().position(|(held, _)| held == peer) {
            Some(at) => at,
            None => {
                self.rounds.push((*peer, 0));
                self.rounds.len() - 1
            }
        };
        let Some((_, rounds)) = self.rounds.get_mut(at) else {
            return (self.wait_ms)(0);
        };
        let wait_ms = (self.wait_ms)(*rounds);
        *rounds = rounds.saturating_add(1);
        wait_ms
    }

    fn retry_restart(&mut self, peer: &DirectoryZid) {
        self.rounds.retain(|(held, _)| held != peer);
    }
}

/// The peers a host holds by their zid.
pub struct HeldPeers {
    own: DirectoryZid,
    /// Made by the first open: a host asked to hold no peer keeps no table of them.
    planner: Option<Block<Planner>>,
    /// The locators last known of the peers, kept past the host's own knowledge: a peer whose one
    /// link is lost leaves a router's graph with it, and is dialled where it was reached.
    directory: Option<Box<LocatorDirectory<LOCATORS>>>,
    next_id: PlanId,
    /// The dials under way.
    dials: Vec<Face>,
    /// The faces the peers' sessions are.
    held: Vec<Face>,
    waits: Vec<Wait>,
    rounds: Vec<(DirectoryZid, u32)>,
}

impl HeldPeers {
    /// No peer held by the host whose zid is `own`.
    pub fn new(own: DirectoryZid) -> Self {
        Self {
            own,
            planner: None,
            directory: None,
            next_id: 0,
            dials: Vec::new(),
            held: Vec::new(),
            waits: Vec::new(),
            rounds: Vec::new(),
        }
    }

    /// Hold `peer` from now on: dial it, now and after each loss, until [`Self::withdraw`]. `Err`
    /// where there is no room to hold one more.
    pub fn open(
        &mut self,
        host: &impl PeerHost,
        peer: DirectoryZid,
    ) -> Result<(), PeerTableRefusal> {
        self.make_room()?;
        self.settle(host);
        self.start(host, peer)
            .unwrap_or(Err(PeerTableRefusal::Full))
    }

    /// Hold `peer` from now on by the sessions it opens itself: none is dialled. A session of its
    /// own that stands already is held at once. `Err` where there is no room to hold one more.
    pub fn open_passive(
        &mut self,
        host: &impl PeerHost,
        peer: DirectoryZid,
    ) -> Result<(), PeerTableRefusal> {
        self.make_room()?;
        let held = self.plan(host, |planner, ports, next_id, emit| {
            planner.open_passive(peer, ports, next_id, emit)
        });
        self.settle(host);
        held.unwrap_or(Err(PeerTableRefusal::Full))
    }

    /// Hold `peer` no more: its machine stops, and is not started again but by an open. The faces
    /// whose dials for it are under way, which the host lets go of; the links it has are the
    /// host's to end.
    pub fn withdraw(&mut self, host: &impl PeerHost, peer: DirectoryZid) -> Vec<u64> {
        // Where the peer is reached is read before its link goes, for an open that names it later.
        self.learn(host, &peer);
        self.settle(host);
        let dialled = self
            .dials
            .iter()
            .filter(|dial| dial.peer == peer)
            .map(|dial| dial.face)
            .collect();
        self.plan(host, |planner, ports, next_id, emit| {
            planner.withdraw(&peer, Some(peer), ports, next_id, emit);
        });
        dialled
    }

    /// Where the machine of `peer` stood at the last pass; `None` for one the host was never asked
    /// to hold.
    pub fn state(&self, peer: &DirectoryZid) -> Option<PeerConnectionState> {
        self.planner.as_ref()?.state(peer)
    }

    /// Whether a peer is held, or a dial of one is under way: whether a pass may come to anything.
    pub fn is_at_work(&self) -> bool {
        !self.dials.is_empty()
            || self
                .planner
                .as_ref()
                .is_some_and(|planner| planner.machines().any(|(_, state, _)| state.in_intent()))
    }

    fn make_room(&mut self) -> Result<(), PeerTableRefusal> {
        if self.planner.is_none() {
            self.planner = Planner::try_boxed();
        }
        match self.planner {
            Some(_) => Ok(()),
            None => Err(PeerTableRefusal::Full),
        }
    }

    /// Start the machine of `peer`, which resolves and dials it.
    fn start(
        &mut self,
        host: &impl PeerHost,
        peer: DirectoryZid,
    ) -> Option<Result<(), PeerTableRefusal>> {
        self.learn(host, &peer);
        self.plan(host, |planner, ports, next_id, emit| {
            planner.open(peer, ports, next_id, emit)
        })
    }

    /// Keep the locators the host knows `peer` by now, in the place of those kept before; a peer
    /// it knows by none keeps its own.
    fn learn(&mut self, host: &impl PeerHost, peer: &DirectoryZid) {
        let locators = host.locators_of(peer);
        if locators.is_empty() {
            return;
        }
        let now_ms = host.now_ms();
        let directory = self.directory.get_or_insert_with(LocatorDirectory::boxed);
        directory.withdraw(peer, LocatorSource::Linkstate);
        // The latest confirmed is dialled first, so the first of the peer's own order comes last.
        for locator in locators.iter().rev() {
            // One the directory has no room for is not dialled, and the directory counts it.
            let _ = directory.confirm(
                *peer,
                locator,
                LocatorSource::Linkstate,
                now_ms,
                Lifetime::Permanent,
            );
        }
    }

    /// Read what the host holds and tell each machine what came of it.
    pub fn settle(&mut self, host: &impl PeerHost) {
        if self.planner.is_none() {
            return;
        }
        let now_ms = host.now_ms();
        for dial in self.dials.clone() {
            let stands = host.dial_stands(dial.face);
            if stands == DialStands::UnderWay {
                continue;
            }
            self.dials.retain(|under_way| under_way.id != dial.id);
            let end = match stands {
                DialStands::Up => DialEnd::Established {
                    remote: Some(dial.peer),
                },
                DialStands::OtherNode => DialEnd::Mismatch,
                // The link may have ended because the peer is held by another face, its own
                // session to the host or one the dial's link joined.
                _ => self
                    .held_already(host, dial.peer)
                    .unwrap_or(DialEnd::Failed),
            };
            let keeps = self.plan(host, |planner, ports, next_id, emit| {
                planner.dial_ended(dial.id, end, ports, next_id, emit)
            });
            if keeps == Some(Some(true)) {
                self.held.push(dial);
            }
        }
        for held in self.held.clone() {
            if !host.face_reaches(held.face, &held.peer) {
                self.held.retain(|kept| kept.id != held.id);
                self.plan(host, |planner, ports, next_id, emit| {
                    planner.face_down(held.id, ports, next_id, emit)
                });
            }
        }
        for wait in self.waits.clone() {
            if wait.due_ms <= now_ms {
                self.waits.retain(|kept| kept.generation != wait.generation);
                self.learn(host, &wait.peer);
                self.plan(host, |planner, ports, next_id, emit| {
                    planner.retry_due(wait.peer, wait.generation, ports, next_id, emit)
                });
            }
        }
        let standing: Vec<_> = self
            .planner
            .iter()
            .flat_map(|planner| planner.machines())
            .map(|(peer, state, _)| (*peer, state))
            .collect();
        for (peer, stands) in standing {
            match stands {
                // Only a session whose key proved the peer's zid is the one waited for.
                PeerConnectionState::Passive => {
                    if let Some(face) = host.face_with(&peer, true) {
                        let id = self.name(face, peer);
                        self.plan(host, |planner, ports, next_id, emit| {
                            planner.inbound_up(peer, id, ports, next_id, emit)
                        });
                    }
                }
                PeerConnectionState::NoLocator => {
                    if !host.locators_of(&peer).is_empty() {
                        self.start(host, peer);
                    }
                }
                _ => {}
            }
        }
    }

    /// The end of a dial for `peer`, which the host holds by a face of another making, where one
    /// stands.
    fn held_already(
        &mut self,
        host: &impl PeerHost,
        peer: DirectoryZid,
    ) -> Option<DialEnd<PlanId>> {
        let face = host.face_with(&peer, false)?;
        Some(DialEnd::AlreadyHeld {
            held: self.name(face, peer),
            remote: Some(peer),
        })
    }

    /// Make `call` of the planner and do what it asks for: `None` where there is none.
    fn plan<R>(
        &mut self,
        host: &impl PeerHost,
        call: impl FnOnce(&mut Planner, &mut Ports<'_>, &mut PlanId, &mut dyn FnMut(Action)) -> R,
    ) -> Option<R> {
        let now_ms = host.now_ms();
        let mut asked = VecDeque::new();
        let answer = self.ask(host, now_ms, &mut asked, call)?;
        while let Some(action) = asked.pop_front() {
            match action {
                PeerAction::Dial { id, key, target } => {
                    // A peer the host holds already is not dialled: a second link to it would
                    // be refused, or be one more link of the same session.
                    let end = match self.held_already(host, key) {
                        Some(held) => held,
                        None => match host.dial(&target, key) {
                            Ok(face) => {
                                self.dials.push(Face {
                                    id,
                                    face,
                                    peer: key,
                                });
                                continue;
                            }
                            Err(NotDialled::NoFace) => DialEnd::NoSlot,
                            Err(NotDialled::Refused) => DialEnd::Failed,
                        },
                    };
                    self.ask(host, now_ms, &mut asked, |planner, ports, next_id, emit| {
                        planner.dial_ended(id, end, ports, next_id, emit)
                    });
                }
                PeerAction::Retry {
                    key,
                    generation,
                    after_ms,
                    ..
                } => {
                    self.waits.retain(|wait| wait.peer != key);
                    self.waits.push(Wait {
                        peer: key,
                        generation,
                        due_ms: now_ms.saturating_add(after_ms),
                    });
                }
                // The links of a peer that is closed are ordered closed by the close itself,
                // which counts them.
                PeerAction::Close { id } => self.held.retain(|held| held.id != id),
            }
        }
        Some(answer)
    }

    /// Make `call` of the planner, what it asks for put at the end of `asked`.
    fn ask<R>(
        &mut self,
        host: &impl PeerHost,
        now_ms: u64,
        asked: &mut VecDeque<Action>,
        call: impl FnOnce(&mut Planner, &mut Ports<'_>, &mut PlanId, &mut dyn FnMut(Action)) -> R,
    ) -> Option<R> {
        let wait_ms = |rounds| host.redial_wait_ms(rounds);
        let mut ports = Ports {
            own: &self.own,
            directory: self.directory.as_deref(),
            now_ms,
            rounds: &mut self.rounds,
            wait_ms: &wait_ms,
        };
        let planner = self.planner.as_mut()?;
        Some(call(
            planner,
            &mut ports,
            &mut self.next_id,
            &mut |action| {
                asked.push_back(action);
            },
        ))
    }
}

impl HeldPeers {
    /// The name the planner is given for `face`, which holds `peer` and which it did not dial.
    fn name(&mut self, face: u64, peer: DirectoryZid) -> PlanId {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.held.push(Face { id, face, peer });
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: DirectoryZid = [1; 16];
    const PEER: DirectoryZid = [2; 16];

    fn directory(peer: DirectoryZid, locators: &[&str]) -> Box<LocatorDirectory<LOCATORS>> {
        let mut directory = LocatorDirectory::boxed();
        for locator in locators {
            directory
                .confirm(
                    peer,
                    locator,
                    LocatorSource::Linkstate,
                    0,
                    Lifetime::Permanent,
                )
                .expect("a row");
        }
        directory
    }

    /// Each round without a session dials the next locator, and waits as long as the session waits
    /// after so many; a session starts both over. Turned red by a round that dials the locator of
    /// the last again, or a wait counted from another round.
    #[test]
    fn each_round_takes_the_next_locator_and_the_wait_of_its_count() {
        let held = directory(PEER, &["tcp/10.0.0.1:1", "nothing", "tcp/10.0.0.2:2"]);
        let mut rounds = Vec::new();
        let mut ports = Ports {
            own: &OWN,
            directory: Some(&held),
            now_ms: 0,
            rounds: &mut rounds,
            wait_ms: &|rounds| 10 * u64::from(rounds),
        };
        let first = ports.dialable(&PEER).expect("a locator");
        assert_eq!(ports.dialable(&PEER).as_ref(), Some(&first), "asked twice");
        assert_eq!(ports.retry_wait_ms(&PEER), 0);
        let second = ports.dialable(&PEER).expect("a locator");
        assert_ne!(first, second);
        assert!([&first, &second]
            .iter()
            .all(|text| text.starts_with("tcp/")));
        assert_eq!(ports.retry_wait_ms(&PEER), 10);
        assert_eq!(ports.dialable(&PEER).as_ref(), Some(&first), "round again");
        ports.retry_restart(&PEER);
        assert_eq!(ports.retry_wait_ms(&PEER), 0);
    }

    /// Nothing is dialled for the node itself, for a peer with no locator, or for one whose every
    /// locator reads as none. Turned red by a node that dials itself where its graph names it.
    #[test]
    fn a_node_dials_neither_itself_nor_a_peer_it_knows_no_locator_of() {
        for (peer, locators) in [
            (OWN, &["tcp/10.0.0.1:1"][..]),
            (PEER, &["nothing"]),
            (PEER, &[]),
        ] {
            let held = directory(peer, locators);
            let ports = Ports {
                own: &OWN,
                directory: Some(&held),
                now_ms: 0,
                rounds: &mut Vec::new(),
                wait_ms: &|_| 0,
            };
            assert_eq!(ports.dialable(&peer), None, "{locators:?}");
        }
    }

    /// A host whose sessions a test writes down.
    #[derive(Default)]
    struct Host {
        now_ms: core::cell::Cell<u64>,
        locators: Vec<String>,
        refuses: Option<NotDialled>,
        /// What was dialled, each as the face its number counts to.
        dialled: core::cell::RefCell<Vec<String>>,
        stands: core::cell::Cell<Option<DialStands>>,
        /// The face the peer is reached at, and whether its key proved its zid.
        reached: core::cell::Cell<Option<(u64, bool)>>,
    }

    impl PeerHost for Host {
        fn now_ms(&self) -> u64 {
            self.now_ms.get()
        }

        fn dial(&self, locator: &str, _peer: DirectoryZid) -> Result<u64, NotDialled> {
            if let Some(refusal) = self.refuses {
                return Err(refusal);
            }
            let mut dialled = self.dialled.borrow_mut();
            dialled.push(locator.into());
            Ok(dialled.len() as u64)
        }

        fn dial_stands(&self, _face: u64) -> DialStands {
            self.stands.get().unwrap_or(DialStands::UnderWay)
        }

        fn face_reaches(&self, face: u64, _peer: &DirectoryZid) -> bool {
            self.reached.get().is_some_and(|(held, _)| held == face)
        }

        fn face_with(&self, _peer: &DirectoryZid, proven: bool) -> Option<u64> {
            self.reached
                .get()
                .filter(|(_, proved)| *proved || !proven)
                .map(|(face, _)| face)
        }

        fn locators_of(&self, _peer: &DirectoryZid) -> Vec<String> {
            self.locators.clone()
        }

        fn redial_wait_ms(&self, _rounds: u32) -> u64 {
            1_000
        }
    }

    fn host() -> Host {
        Host {
            locators: Vec::from(["tcp/10.0.0.1:1".into(), "tcp/10.0.0.2:2".into()]),
            ..Host::default()
        }
    }

    /// The first locator the host names is dialled first; a dial that comes to nothing waits, and
    /// the next is dialled once the wait is over and not before; a link that comes up is held until
    /// it is lost, and a withdrawn peer is dialled no more. Turned red by a pass that leaves out one
    /// of them.
    #[test]
    fn a_pass_tells_each_machine_what_came_of_its_dial() {
        use PeerConnectionState as S;

        let host = host();
        let mut peers = HeldPeers::new(OWN);
        assert_eq!(peers.state(&PEER), None);
        assert!(!peers.is_at_work());
        peers.open(&host, PEER).expect("room");
        assert_eq!(peers.state(&PEER), Some(S::Connecting));
        host.stands.set(Some(DialStands::Gone));
        peers.settle(&host);
        assert_eq!(peers.state(&PEER), Some(S::Backoff));
        host.now_ms.set(999);
        peers.settle(&host);
        assert_eq!(host.dialled.borrow().len(), 1, "the wait is not over");
        host.now_ms.set(1_000);
        host.stands.set(None);
        peers.settle(&host);
        assert_eq!(*host.dialled.borrow(), host.locators);
        host.stands.set(Some(DialStands::Up));
        host.reached.set(Some((2, false)));
        peers.settle(&host);
        assert_eq!(peers.state(&PEER), Some(S::Established));
        host.reached.set(None);
        peers.settle(&host);
        assert_eq!(peers.state(&PEER), Some(S::Backoff));
        assert!(peers.withdraw(&host, PEER).is_empty());
        assert_eq!(peers.state(&PEER), Some(S::Idle));
        assert!(!peers.is_at_work());
        host.now_ms.set(1_000_000);
        peers.settle(&host);
        assert_eq!(host.dialled.borrow().len(), 2, "dialled no more");
    }

    /// A dial the host has no place for, one it refuses, one another node answers and one for a peer
    /// it holds already are each what they are. Turned red by one told as another.
    #[test]
    fn each_end_of_a_dial_is_its_own() {
        use PeerConnectionState as S;

        for (refuses, stands) in [
            (Some(NotDialled::NoFace), S::NoSlot),
            (Some(NotDialled::Refused), S::Backoff),
        ] {
            let host = Host { refuses, ..host() };
            let mut peers = HeldPeers::new(OWN);
            peers.open(&host, PEER).expect("room");
            assert_eq!(peers.state(&PEER), Some(stands));
        }

        let host = host();
        let mut peers = HeldPeers::new(OWN);
        peers.open(&host, PEER).expect("room");
        assert_eq!(peers.withdraw(&host, PEER), [1], "the dial under way");
        assert!(peers.is_at_work(), "until it ends");

        let mut peers = HeldPeers::new(OWN);
        peers.open(&host, PEER).expect("room");
        host.stands.set(Some(DialStands::OtherNode));
        peers.settle(&host);
        assert_eq!(peers.state(&PEER), Some(S::IdentityMismatch));

        host.reached.set(Some((9, false)));
        let dialled = host.dialled.borrow().len();
        let mut peers = HeldPeers::new(OWN);
        peers.open(&host, PEER).expect("room");
        assert_eq!(peers.state(&PEER), Some(S::Established));
        assert_eq!(host.dialled.borrow().len(), dialled, "held already");
    }

    /// A peer waited for is held by a session whose key proved its zid, one that stands as it is
    /// opened among them, and is never dialled. A peer with no locator is dialled once one is known.
    /// Turned red by a stated zid taken for a proved one, or a machine left without a locator.
    #[test]
    fn a_peer_waited_for_is_held_by_what_it_waits_for_alone() {
        use PeerConnectionState as S;

        let mut host = host();
        host.reached.set(Some((9, false)));
        let mut peers = HeldPeers::new(OWN);
        peers.open_passive(&host, PEER).expect("room");
        assert_eq!(peers.state(&PEER), Some(S::Passive));
        host.reached.set(Some((9, true)));
        peers.settle(&host);
        assert_eq!(peers.state(&PEER), Some(S::PassiveUp));
        host.reached.set(None);
        peers.settle(&host);
        assert_eq!(peers.state(&PEER), Some(S::Passive));
        assert!(host.dialled.borrow().is_empty());

        let locators = core::mem::take(&mut host.locators);
        let mut peers = HeldPeers::new(OWN);
        peers.open(&host, PEER).expect("room");
        assert_eq!(peers.state(&PEER), Some(S::NoLocator));
        host.locators = locators;
        peers.settle(&host);
        assert_eq!(peers.state(&PEER), Some(S::Connecting));
    }
}
