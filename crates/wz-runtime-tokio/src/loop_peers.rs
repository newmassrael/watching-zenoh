// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The peers a face loop is told to hold, each driven by its connection
//! machine (decision D5 of `docs/session-lifecycle-intent.md`).
//!
//! A peer is named one of two ways (decision D7: a target is a zid or a
//! locator). A lifecycle `open` names a NODE by its zid, and the machine dials
//! the candidates the loop's directory holds for it (decision D3), each for its
//! zid (decision D4). A configured `connect/endpoints` member names an ENDPOINT,
//! and the machine dials that locator for no node. Its
//! [`PeerTable`](wz_session_core::peer_table::PeerTable) entry is
//! the machine either way.
//!
//! The bookkeeping of the machines (which face a dial opened, which peer each held
//! face is held for, which retry timer is still its peer's) is written once for
//! every profile, in [`wz_session_core::peer_planner`]. This module is what an
//! AP face loop adds to it: what names a peer ([`PeerKey`]), the configured
//! endpoints and how each is dialled, the loop's directory the candidates of a
//! node come from, and the retry schedule (upstream's `connect/retry`, with an
//! endpoint's own `#` overrides laid over it). Those are the planner's ports.
//!
//! It is a PLANNER, not a driver: every call returns the
//! [`PeerAction`]s the
//! loop is to take (dial this target as this face, wake me for this peer after
//! this long, drop this face), and the loop takes them. Nothing here awaits,
//! dials or holds a socket, so the whole of the peer lifecycle is reachable by
//! a unit test without a loop, a listener or a peer.

use std::collections::{BTreeMap, BTreeSet};

use wz_session_core::locator_directory::DirectoryZid;
use wz_session_core::peer_connection::PeerConnectionState;
use wz_session_core::peer_planner::{Block, PeerPlanner, PeerPorts};

use crate::accept_loop::{
    candidate_locators, first_dialable_locator, FaceId, LoopDirectory, RedialSchedule,
};
use crate::retry_period::RetryPolicy;
use crate::session_open::{MeshDialKey, MeshDialTarget};

/// How many peers a face loop can be told to hold, nodes and endpoints together.
pub const LOOP_PEER_ROWS: usize = 256;

/// How many dials a face loop can have in flight for its peers, with the ones a
/// peer stopped wanting while they ran, which stay until they end.
pub const LOOP_PEER_DIALS: usize = 2 * LOOP_PEER_ROWS;

/// What names a peer the loop holds.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum PeerKey {
    /// A node a lifecycle `open` named, by its zid in its sixteen-byte form.
    Node(DirectoryZid),
    /// A member of the configured connect list.
    Endpoint(EndpointKey),
}

/// A member of the configured connect list: the endpoint's pre-handshake identity and which
/// listing of it the member is. Upstream starts a connector for every listed endpoint, the same
/// one listed twice included (`zenoh/src/net/runtime/orchestrator.rs` @
/// `async fn connect_peers_multiply_links(`), and a session that holds more than one link is
/// reached by listing its endpoint as many times; so each listing is a peer of its own, with its
/// own machine, dial and wait, and not one peer per address.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct EndpointKey {
    /// The endpoint's pre-handshake identity.
    pub at: MeshDialKey,
    /// How many members before this one name the same endpoint: 0 for its first listing.
    pub listing: u16,
}

impl EndpointKey {
    /// The first listing of `at`.
    pub fn first(at: MeshDialKey) -> Self {
        Self { at, listing: 0 }
    }
}

impl std::fmt::Display for EndpointKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.at)?;
        if self.listing > 0 {
            write!(f, " (listing {})", u32::from(self.listing) + 1)?;
        }
        Ok(())
    }
}

impl std::fmt::Display for PeerKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Node(zid) => {
                f.write_str("node ")?;
                zid.iter().try_for_each(|b| write!(f, "{b:02x}"))
            }
            Self::Endpoint(key) => write!(f, "endpoint {key}"),
        }
    }
}

/// What the loop is to do for the peers it holds: dial a target as a face, report
/// a retry timer after a wait, or (with the close seam) drop a face.
pub type PeerAction = wz_session_core::peer_planner::PeerAction<PeerKey, FaceId, MeshDialTarget>;

/// How a dial the planner asked for ended.
pub type DialEnd = wz_session_core::peer_planner::DialEnd<FaceId>;

/// The loop's state the planner reads: the directory and the clock.
pub struct PeerContext<'a> {
    /// The loop's locator directory (decision D3).
    pub directory: &'a LoopDirectory,
    /// The loop's monotonic clock, in milliseconds.
    pub now_ms: u64,
}

/// What an AP face loop answers for the planner.
struct LoopPorts<'a> {
    cx: &'a PeerContext<'a>,
    /// How to dial each configured endpoint the loop holds.
    endpoints: &'a BTreeMap<EndpointKey, MeshDialTarget>,
    /// Each peer's retry schedule while it is down.
    retry: &'a mut RedialSchedule<PeerKey>,
}

impl PeerPorts<PeerKey> for LoopPorts<'_> {
    type Target = MeshDialTarget;

    /// What to dial for `key`: a node's first candidate that can be dialled from
    /// this loop, made for its zid, or an endpoint's own plan.
    fn dialable(&self, key: &PeerKey) -> Option<MeshDialTarget> {
        match key {
            PeerKey::Node(zid) => {
                first_dialable_locator(&candidate_locators(self.cx.directory, zid, self.cx.now_ms))
                    .map(|target| target.for_node(*zid))
            }
            PeerKey::Endpoint(endpoint) => self.endpoints.get(endpoint).cloned(),
        }
    }

    fn retry_wait_ms(&mut self, key: &PeerKey) -> u64 {
        let overrides = match key {
            PeerKey::Endpoint(endpoint) => self
                .endpoints
                .get(endpoint)
                .and_then(|target| target.locator.retry()),
            PeerKey::Node(_) => None,
        };
        self.retry.next_ms(key, overrides)
    }

    fn retry_restart(&mut self, key: &PeerKey) {
        self.retry.forget(key);
    }
}

/// The planner of an AP face loop, over the loop's own peer keys and faces.
type LoopPlanner = PeerPlanner<PeerKey, FaceId, LOOP_PEER_ROWS, LOOP_PEER_DIALS>;

/// The peers a face loop holds, and what it is doing for each.
pub struct LoopPeers {
    /// Made by the first open: a loop told to hold no peer asks the heap for no table, and an open
    /// the heap has no room for is refused as one the table has no row for.
    planner: Option<Block<LoopPlanner>>,
    /// How to dial each configured endpoint the planner holds: the scheme and
    /// the `#` retry overrides the operator wrote, by the member's key.
    endpoints: BTreeMap<EndpointKey, MeshDialTarget>,
    /// Each peer's retry schedule while it is down.
    retry: RedialSchedule<PeerKey>,
}

impl LoopPeers {
    /// No peer held, retries on `policy` (upstream's `connect/retry`).
    pub fn new(policy: RetryPolicy) -> Self {
        Self {
            planner: None,
            endpoints: BTreeMap::new(),
            retry: RedialSchedule::new(policy),
        }
    }

    /// `open` for the node `zid`, which the authority admitted. A node already
    /// held or being reached is unchanged (decision D6).
    pub fn open_node(
        &mut self,
        zid: DirectoryZid,
        cx: &PeerContext<'_>,
        next_id: &mut u64,
    ) -> Vec<PeerAction> {
        self.open(PeerKey::Node(zid), cx, next_id)
    }

    /// `open` in its passive form for the node `zid` (decision D10): the loop waits for the
    /// node's own session and dials nothing. A node already held or being reached is unchanged.
    pub fn open_node_passive(
        &mut self,
        zid: DirectoryZid,
        cx: &PeerContext<'_>,
        next_id: &mut u64,
    ) -> Vec<PeerAction> {
        self.open_with(PeerKey::Node(zid), true, cx, next_id)
    }

    /// The node `zid` opened a session to this loop, held as face `id`: a node waiting under a
    /// passive intent holds it from now on (decision D10). Nothing else changes, and a session
    /// of a node the loop is not waiting for is no concern of the planner's.
    pub fn inbound_up(
        &mut self,
        zid: DirectoryZid,
        id: FaceId,
        cx: &PeerContext<'_>,
        next_id: &mut u64,
    ) -> Vec<PeerAction> {
        let key = PeerKey::Node(zid);
        self.plan(cx, |planner, ports, emit| {
            planner.inbound_up(key.clone(), id, ports, next_id, emit)
        })
        .map(|(_, actions)| actions)
        .unwrap_or_default()
    }

    /// A source gave the directory a hint for the node `zid`. A node that was opened before
    /// anything could be dialled for it waits in `NoLocator`, which only a start leaves
    /// (decision D15), so it starts again here with no second `open`. A node in any other
    /// state, and one this loop was never asked to hold, is left as it is.
    pub fn locator_learned(
        &mut self,
        zid: DirectoryZid,
        cx: &PeerContext<'_>,
        next_id: &mut u64,
    ) -> Vec<PeerAction> {
        let key = PeerKey::Node(zid);
        if self.state(&key) != Some(PeerConnectionState::NoLocator) {
            return Vec::new();
        }
        self.open(key, cx, next_id)
    }

    /// The configured connect endpoints change: `targets` join them, and with
    /// `replace` they are the whole of them. An endpoint a replace leaves out is
    /// forgotten: it is not dialled again when it drops, and a live session to
    /// it is left standing (upstream's shape, `PeerTable::forget` of
    /// `wz_session_core::peer_table`). An
    /// endpoint already held or being reached is unchanged, and one its machine
    /// refused tries again (decision D6). A member's dial plan is taken from
    /// `targets`, so a member listed again with another scheme or another `#`
    /// retry span is dialled that way from its next dial.
    ///
    /// An endpoint `targets` names more than once is that many members, told apart by
    /// [`EndpointKey::listing`] in the order `targets` names them, so a list that names one
    /// endpoint twice holds two machines and dials it twice.
    pub fn set_endpoints(
        &mut self,
        targets: Vec<MeshDialTarget>,
        replace: bool,
        cx: &PeerContext<'_>,
        next_id: &mut u64,
    ) -> Vec<PeerAction> {
        let members = Self::members(targets);
        if replace {
            let listed: BTreeSet<&EndpointKey> = members.iter().map(|(key, _)| key).collect();
            let gone: Vec<EndpointKey> = self
                .endpoints
                .keys()
                .filter(|key| !listed.contains(key))
                .cloned()
                .collect();
            for key in gone {
                self.forget(&PeerKey::Endpoint(key));
            }
        }
        let mut actions = Vec::new();
        for (key, target) in members {
            self.endpoints.insert(key.clone(), target);
            actions.extend(self.open(PeerKey::Endpoint(key), cx, next_id));
        }
        actions
    }

    /// `targets` as members of the connect list: each with its listing among the members
    /// before it that name the same endpoint.
    fn members(targets: Vec<MeshDialTarget>) -> Vec<(EndpointKey, MeshDialTarget)> {
        let mut seen: BTreeMap<MeshDialKey, u16> = BTreeMap::new();
        targets
            .into_iter()
            .map(|target| {
                let listing = seen.entry(target.key.clone()).or_insert(0);
                let key = EndpointKey {
                    at: target.key.clone(),
                    listing: *listing,
                };
                *listing = listing.saturating_add(1);
                (key, target)
            })
            .collect()
    }

    /// The configured endpoints the loop holds.
    pub fn endpoints(&self) -> impl Iterator<Item = &MeshDialTarget> + '_ {
        self.endpoints.values()
    }

    /// The retry timer `generation` of `key` fired. A timer whose arming is no
    /// longer the peer's changes nothing.
    pub fn retry_due(
        &mut self,
        key: PeerKey,
        generation: u64,
        cx: &PeerContext<'_>,
        next_id: &mut u64,
    ) -> Vec<PeerAction> {
        self.plan(cx, |planner, ports, emit| {
            planner.retry_due(key, generation, ports, next_id, emit)
        })
        .map(|(_, actions)| actions)
        .unwrap_or_default()
    }

    /// Whether face `id` is a dial this planner asked for.
    pub fn is_dialing(&self, id: FaceId) -> bool {
        self.planner
            .as_ref()
            .is_some_and(|planner| planner.is_dialing(id))
    }

    /// Whether face `id` is a dial this planner made for a node, which the loop
    /// holds by one face.
    pub fn dials_a_node(&self, id: FaceId) -> bool {
        matches!(
            self.planner
                .as_ref()
                .and_then(|planner| planner.dial_key(id)),
            Some(PeerKey::Node(_))
        )
    }

    /// The dial of face `id` ended as `end`. `None` when the face is not one of
    /// this planner's dials. The `bool` says whether the loop is to hold the face.
    pub fn dial_ended(
        &mut self,
        id: FaceId,
        end: DialEnd,
        cx: &PeerContext<'_>,
        next_id: &mut u64,
    ) -> Option<(bool, Vec<PeerAction>)> {
        let (keep, actions) = self.plan(cx, |planner, ports, emit| {
            planner.dial_ended(id, end, ports, next_id, emit)
        })?;
        keep.map(|keep| (keep, actions))
    }

    /// Face `id` died. `None` when it is not a face a peer is held by.
    pub fn face_down(
        &mut self,
        id: FaceId,
        cx: &PeerContext<'_>,
        next_id: &mut u64,
    ) -> Option<Vec<PeerAction>> {
        let (held, actions) = self.plan(cx, |planner, ports, emit| {
            planner.face_down(id, ports, next_id, emit)
        })?;
        held.then_some(actions)
    }

    /// `close` for the node `zid` (decision D6): every machine that holds it,
    /// its own and that of each endpoint whose last session reached it, is
    /// stopped. A session it holds is closed, a dial it runs is dropped and a
    /// wait it is in is cancelled, and the peer is not dialled again until an
    /// `open`, or a connect-list edit naming the endpoint, starts it. The
    /// machine stays in the table, `Idle`.
    #[cfg(feature = "session-close-ingress")]
    pub fn withdraw(
        &mut self,
        zid: &DirectoryZid,
        cx: &PeerContext<'_>,
        next_id: &mut u64,
    ) -> Vec<PeerAction> {
        self.plan(cx, |planner, ports, emit| {
            planner.withdraw(zid, Some(PeerKey::Node(*zid)), ports, next_id, emit)
        })
        .map(|(_, actions)| actions)
        .unwrap_or_default()
    }

    /// The state of `key`'s machine.
    pub fn state(&self, key: &PeerKey) -> Option<PeerConnectionState> {
        self.planner.as_ref().and_then(|planner| planner.state(key))
    }

    /// Every machine, as the loop publishes it for the status query (decision
    /// D6): by the zid it is read by, a node's own and an endpoint's last
    /// session's, the node's machine first and then its endpoints in order. An
    /// endpoint that has not reached a node has no zid to be read by and is left
    /// out.
    #[cfg(feature = "session-close-ingress")]
    pub fn board_rows(&self) -> crate::peer_board::BoardRows {
        let mut rows = crate::peer_board::BoardRows::new();
        for (key, state, remote) in self.planner.iter().flat_map(|planner| planner.machines()) {
            let (zid, endpoint) = match key {
                PeerKey::Node(zid) => (*zid, None),
                PeerKey::Endpoint(endpoint) => match remote {
                    Some(zid) => (*zid, Some(endpoint.to_string())),
                    None => continue,
                },
            };
            let words = state.words();
            rows.entry(zid)
                .or_default()
                .push(crate::peer_board::BoardRow {
                    endpoint,
                    state: words.state,
                    cause: words.cause,
                    in_intent: state.in_intent(),
                });
        }
        for machines in rows.values_mut() {
            machines.sort_by(|a, b| a.endpoint.cmp(&b.endpoint));
        }
        rows
    }

    /// Run one call of the planner against the loop's ports, and return what it
    /// answered with the actions it asked for; `None` before an open made the planner,
    /// when no peer is held. An operator is told of the wait
    /// that follows a lost session at `info` and of the others at `debug`.
    fn plan<R>(
        &mut self,
        cx: &PeerContext<'_>,
        call: impl FnOnce(&mut LoopPlanner, &mut LoopPorts<'_>, &mut dyn FnMut(PeerAction)) -> R,
    ) -> Option<(R, Vec<PeerAction>)> {
        let planner = self.planner.as_deref_mut()?;
        let mut ports = LoopPorts {
            cx,
            endpoints: &self.endpoints,
            retry: &mut self.retry,
        };
        let mut actions = Vec::new();
        let answer = call(planner, &mut ports, &mut |action| actions.push(action));
        for action in &actions {
            if let PeerAction::Retry {
                key,
                after_ms,
                after_loss,
                ..
            } = action
            {
                if *after_loss {
                    log::info!(
                        "loop peers: {key} lost its session; dialling it again in {after_ms}ms"
                    );
                } else {
                    log::debug!("loop peers: {key} not reached; dialling it again in {after_ms}ms");
                }
            }
        }
        Some((answer, actions))
    }

    /// `open` for `key`: the authority admitted it.
    fn open(&mut self, key: PeerKey, cx: &PeerContext<'_>, next_id: &mut u64) -> Vec<PeerAction> {
        self.open_with(key, false, cx, next_id)
    }

    /// `open` for `key`, or with `passive` its passive form, the planner made if no open
    /// made it before. A key refused, for a table with no row or a heap with no room for the
    /// table, is told to the operator and its endpoint is let go.
    fn open_with(
        &mut self,
        key: PeerKey,
        passive: bool,
        cx: &PeerContext<'_>,
        next_id: &mut u64,
    ) -> Vec<PeerAction> {
        if self.planner.is_none() {
            self.planner = LoopPlanner::try_boxed();
        }
        let planned = self.plan(cx, |planner, ports, emit| {
            if passive {
                planner.open_passive(key.clone(), ports, next_id, emit)
            } else {
                planner.open(key.clone(), ports, next_id, emit)
            }
        });
        let actions = match planned {
            Some((Ok(()), actions)) => return actions,
            Some((Err(why), actions)) => {
                log::warn!("loop peers: no room to hold {key} ({why:?}); refusing the open");
                actions
            }
            None => {
                log::warn!("loop peers: no heap for the peer table; refusing the open of {key}");
                Vec::new()
            }
        };
        if let PeerKey::Endpoint(endpoint) = &key {
            self.endpoints.remove(endpoint);
        }
        actions
    }

    /// Stop working to hold `key`, and leave a session it has standing.
    fn forget(&mut self, key: &PeerKey) {
        if let Some(planner) = self.planner.as_deref_mut() {
            planner.forget(key);
        }
        if let PeerKey::Endpoint(endpoint) = key {
            self.endpoints.remove(endpoint);
        }
        // Its growth goes with it, so a peer listed again later starts from the
        // initial wait rather than the ceiling of the outage before its removal.
        self.retry.forget(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PeerConnectionState as S;

    /// A dial that came up, its remote unnamed.
    const UP: DialEnd = DialEnd::Established { remote: None };

    fn endpoint(text: &str) -> MeshDialTarget {
        let locator =
            wz_session_core::locator::parse_any_locator(text).expect("a fixture locator parses");
        crate::session_open::mesh_dial_plan(locator).expect("a fixture locator is dialable")
    }

    fn the_dial(actions: &[PeerAction]) -> (FaceId, MeshDialTarget) {
        match actions {
            [PeerAction::Dial { id, target, .. }] => (*id, target.clone()),
            other => panic!("expected one dial, got {other:?}"),
        }
    }

    fn the_retry(actions: &[PeerAction]) -> (PeerKey, u64, u64) {
        match actions {
            [PeerAction::Retry {
                key,
                generation,
                after_ms,
                ..
            }] => (key.clone(), *generation, *after_ms),
            other => panic!("expected one retry, got {other:?}"),
        }
    }

    /// A replace forgets an endpoint it leaves out: a dial of it that is running
    /// ends unowned (a session it opens stands), its pending retry is not its
    /// own any more, and an endpoint listed again starts from the initial wait.
    #[test]
    fn a_replace_forgets_what_it_leaves_out_and_a_stale_timer_dials_nothing() {
        let directory = LoopDirectory::boxed();
        let cx = PeerContext {
            directory: &directory,
            now_ms: 0,
        };
        let policy = RetryPolicy {
            period_init_ms: 50,
            period_max_ms: 800,
            period_increase_factor: 4.0,
        };
        let mut peers = LoopPeers::new(policy);
        let mut next_id = 0;
        let kept = endpoint("tcp/127.0.0.1:7208");
        let gone = endpoint("tcp/127.0.0.1:7209");
        let gone_key = PeerKey::Endpoint(EndpointKey::first(gone.key.clone()));
        let mut dials =
            peers.set_endpoints(vec![kept.clone(), gone.clone()], true, &cx, &mut next_id);
        assert_eq!(dials.len(), 2);
        let gone_dial = match dials.remove(1) {
            PeerAction::Dial { id, key, .. } => {
                assert_eq!(key, gone_key);
                id
            }
            other => panic!("expected a dial, got {other:?}"),
        };
        // Two failures grow its wait past the initial one.
        let (_, _, first) = the_retry(
            &peers
                .dial_ended(gone_dial, DialEnd::Failed, &cx, &mut next_id)
                .unwrap()
                .1,
        );
        assert_eq!(first, 50);

        // The replace drops it while it waits.
        let (_, generation, _) = {
            let actions = peers.retry_due(gone_key.clone(), 0, &cx, &mut next_id);
            let (id, _) = the_dial(&actions);
            the_retry(
                &peers
                    .dial_ended(id, DialEnd::Failed, &cx, &mut next_id)
                    .unwrap()
                    .1,
            )
        };
        assert!(
            peers
                .set_endpoints(vec![kept.clone()], true, &cx, &mut next_id)
                .is_empty(),
            "the endpoint kept is already being reached"
        );
        assert_eq!(peers.state(&gone_key), None, "forgotten");
        assert!(
            peers
                .retry_due(gone_key.clone(), generation, &cx, &mut next_id)
                .is_empty(),
            "the timer of a forgotten endpoint dials nothing"
        );

        // Listed again, it dials at once and its first wait is the initial one.
        let (id, _) = the_dial(&peers.set_endpoints(vec![gone.clone()], false, &cx, &mut next_id));
        let (_, fresh, wait) = the_retry(
            &peers
                .dial_ended(id, DialEnd::Failed, &cx, &mut next_id)
                .unwrap()
                .1,
        );
        assert_eq!(wait, 50, "the growth went with the removal");
        assert!(
            peers
                .retry_due(gone_key.clone(), generation, &cx, &mut next_id)
                .is_empty(),
            "the old arming is not the new outage's"
        );
        the_dial(&peers.retry_due(gone_key, fresh, &cx, &mut next_id));
    }

    /// An endpoint listed twice is two members, as upstream starts a connector for each
    /// listing: both are dialled, each is held by its own machine, and a replace that lists it
    /// once keeps the first listing and forgets the second. Keying a member by its address
    /// alone turns the first assertion red: the second listing is the first one again and
    /// dials nothing.
    #[test]
    fn an_endpoint_listed_twice_is_dialled_twice() {
        let directory = LoopDirectory::boxed();
        let cx = PeerContext {
            directory: &directory,
            now_ms: 0,
        };
        let mut peers = LoopPeers::new(RetryPolicy::constant(500));
        let mut next_id = 0;
        let plan = endpoint("tcp/127.0.0.1:7219");
        let first = PeerKey::Endpoint(EndpointKey::first(plan.key.clone()));
        let second = PeerKey::Endpoint(EndpointKey {
            at: plan.key.clone(),
            listing: 1,
        });
        let actions =
            peers.set_endpoints(vec![plan.clone(), plan.clone()], true, &cx, &mut next_id);
        let dials: Vec<(FaceId, PeerKey)> = actions
            .iter()
            .filter_map(|action| match action {
                PeerAction::Dial { id, key, .. } => Some((*id, key.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            dials.iter().map(|(_, key)| key.clone()).collect::<Vec<_>>(),
            vec![first.clone(), second.clone()],
            "one dial per listing: {actions:?}"
        );
        assert_eq!(peers.endpoints().count(), 2);
        for (id, _) in &dials {
            peers.dial_ended(*id, UP, &cx, &mut next_id);
        }
        assert_eq!(peers.state(&first), Some(S::Established));
        assert_eq!(peers.state(&second), Some(S::Established));

        assert!(
            peers
                .set_endpoints(vec![plan], true, &cx, &mut next_id)
                .is_empty(),
            "the first listing is already held"
        );
        assert_eq!(peers.state(&first), Some(S::Established));
        assert_eq!(
            peers.state(&second),
            None,
            "the second listing is forgotten"
        );
        assert_eq!(second.to_string(), "endpoint 127.0.0.1:7219 (listing 2)");
    }

    /// A dial whose endpoint a replace dropped while it ran opens a session the
    /// loop holds, owned by no machine: its loss is not reported.
    #[test]
    fn a_dial_released_by_a_replace_is_held_unowned() {
        let directory = LoopDirectory::boxed();
        let cx = PeerContext {
            directory: &directory,
            now_ms: 0,
        };
        let mut peers = LoopPeers::new(RetryPolicy::constant(1000));
        let mut next_id = 0;
        let plan = endpoint("tcp/127.0.0.1:7210");
        let (id, _) = the_dial(&peers.set_endpoints(vec![plan], false, &cx, &mut next_id));
        assert!(peers
            .set_endpoints(Vec::new(), true, &cx, &mut next_id)
            .is_empty());
        assert!(
            peers.is_dialing(id),
            "its end is still the planner's to answer"
        );
        let (keep, actions) = peers.dial_ended(id, UP, &cx, &mut next_id).unwrap();
        assert!(keep && actions.is_empty(), "held, and nothing asked of it");
        assert!(
            peers.face_down(id, &cx, &mut next_id).is_none(),
            "owned by no machine"
        );
    }
}
