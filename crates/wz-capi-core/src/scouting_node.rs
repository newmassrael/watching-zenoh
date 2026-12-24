// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's OWN scouting: finding, over multicast, the nodes it should connect to.
//!
//! [`crate::scouting`] is `z_scout`: a one-shot survey a program asks for and reads. This is
//! the other thing zenoh does with the same group. A node that is not told where to connect
//! looks for peers and routers itself, and zenoh opens a session to each it is willing to
//! (`zenoh/src/net/runtime/orchestrator.rs` @ `async fn autoconnect_all(`), and a client with
//! nothing to dial scouts for the first one it can open (`connect_first`). Before this the C
//! ABI refused a config that stated no endpoint while scouting was on, so a program that calls
//! `z_open` on a default config, which is what every shipped example does without `-e`, could
//! not open at all.
//!
//! ## What is here and what is not
//!
//! This module resolves WHAT to look for and binds the sockets; the decision about each answer
//! is [`wz_runtime_tokio::scouting_autoconnect::autoconnect_verdict`] and the dial is the
//! drive's (`crate::drive`), face by face on its own task.
//!
//! The other direction, a node that is FOUND answering a Scout with a Hello (R3071), is
//! [`crate::scouting_responder`]'s: a node that looks for others is not one that is looked for, and
//! only the second has a listener.
//!
//! ## Re-scouting is the recovery path
//!
//! The runtime's `serve_autoconnect` posts an intent once per peer for the life of the loop,
//! which is right for the mesh loop that owns a retry schedule of its own. Upstream's
//! `autoconnect_all` has none: it calls `connect_peer` for every Hello of every window, and a
//! peer whose link was lost is dialled again the next time it answers. So this loop posts the
//! intents of every window, and the drive drops one for a peer it already holds a face to or is
//! dialling.

use std::collections::BTreeSet;
use std::future::Future;
use std::io;
use std::net::IpAddr;

use tokio::sync::Notify;

use wz_host_sync::ThreadRole;
use wz_routing_graph::{AutoConnect, Zid};
use wz_runtime_core::TimeSource;
use wz_runtime_tokio::accept_loop::DialIntentSender;
use wz_runtime_tokio::policy::SessionPolicy;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::scouting_autoconnect::{autoconnect_verdict, AutoconnectVerdict};
use wz_runtime_tokio::scouting_fanout::{
    asks_on_the_wildcard, bind_scout_sockets, scout_interface_addresses, ScoutFanOut,
};
use wz_runtime_tokio::scouting_glue::{
    drive_window, HelloList, HelloRecord, ScoutOutcome, ScoutParams, ScoutWindow, ScoutedHello,
};
use wz_runtime_tokio::{LinkDriver, McastSocketConfig, UdpDriver};
use wz_session_core::scouting_host::{SCOUT_INITIAL_PERIOD_MS, SCOUT_MAX_PERIOD_MS};
use wz_session_core::session_zid::SessionZid;

use crate::scouting::SCOUT_TICK_MS;
use wz_platform::caller_span::CallerSpan;

// The plan is the document's, read by the configuration's reader (`wz-open-plan`); the sockets
// and the windows that carry it out are this module's.
pub use wz_open_plan::scouting_plan::{ScoutingConfigError, ScoutingPlan};

/// The interface the GROUP socket is joined on. An IPv4 group is joined on the interface the
/// config names, and an IPv6 group is joined ONCE, on interface 0 -- the kernel's choice -- whatever
/// the config names, as upstream's `bind_mcast_port` does
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `socket.join_multicast_v6(&addr, 0)`). That is why an
/// IPv6 Scout that leaves by a named interface is heard only when the kernel's choice and that
/// interface are the same one: it is a property of the host, and wz keeps it.
///
/// An IPv4 group named an interface list is joined on EACH IPv4 address the list holds, as
/// `bind_mcast_port` joins on each of the addresses `get_interfaces` returned. The bind takes the
/// first, as the address literal its config reads, and [`join_beyond_the_first`] joins the rest.
/// A list that holds no IPv4 address joins nothing upstream; here the bind joins on the kernel's
/// choice, which differs only for a node that hears a Scout it was never going to send one beside.
pub(crate) fn group_join_interface(plan: &ScoutingPlan, named: &[IpAddr]) -> Option<String> {
    if plan.group.is_ipv6() || plan.interface.is_none() {
        return None;
    }
    named
        .iter()
        .find(|address| address.is_ipv4())
        .map(IpAddr::to_string)
}

/// Join an IPv4 `group` on every named IPv4 address beyond the first, which the bind already
/// joined it on. An interface already joined or gone is skipped, as upstream warns and goes on.
pub(crate) fn join_beyond_the_first(group_socket: &UdpDriver, group: IpAddr, named: &[IpAddr]) {
    let IpAddr::V4(group) = group else { return };
    for address in named.iter().filter(|address| address.is_ipv4()).skip(1) {
        if let IpAddr::V4(iface) = address {
            let _ = group_socket.join_multicast_v4_on(group, *iface);
        }
    }
}

/// The config of a node's scouting group socket for `plan`: joined on `join`
/// ([`group_join_interface`]), with the plan's hop limit, and the two link policies as `policy`,
/// the node's snapshot, holds them. Shared by the socket a node scouts on and the one it answers
/// on, so the two are opened alike.
pub(crate) fn group_socket_config<'a>(
    plan: &ScoutingPlan,
    join: Option<&'a str>,
    policy: &SessionPolicy,
) -> McastSocketConfig<'a> {
    McastSocketConfig {
        iface: join,
        ttl: plan.ttl,
        ..McastSocketConfig::of_policy(policy)
    }
}

/// The addresses a Scout leaves by when the config names `interface`, read as upstream's
/// `get_interfaces` reads it: a comma-separated list, each part trimmed, an ADDRESS LITERAL being
/// that address of either family whether or not this host holds it
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `name.trim().parse::<IpAddr>()`), and a NAME being
/// the FIRST IPv4 address of the interface it names, up or not. A part that finds nothing is left
/// out, so the list can be empty and the node then scouts by nothing. See
/// [`wz_runtime_tokio::link_interfaces::scouting_interface_addresses`], which decides it.
pub(crate) fn named_interface_addresses(interface: &str) -> Vec<IpAddr> {
    wz_runtime_tokio::link_interfaces::scouting_interface_addresses(
        interface,
        wz_runtime_tokio::link_interfaces::first_ipv4_of_interface_named,
    )
}

/// The scouting sockets of one node, bound: the group joined and a Scout sent from every
/// interface that can carry one.
///
/// Bound apart from [`Self::autoconnect`] so that a node which cannot bind fails its OPEN, as
/// upstream's `start_scout` does with the `?` on its multicast bind, rather than finding out on a
/// task nobody is watching.
pub struct ScoutLink {
    driver: ScoutFanOut,
}

impl ScoutLink {
    /// Join `plan`'s group and bind its ask sockets, under `policy`, the node's snapshot.
    pub async fn bind(plan: &ScoutingPlan, policy: &SessionPolicy) -> io::Result<Self> {
        let (group_socket, ask, refused) = Self::sockets(plan, policy).await;
        let (driver, _shape) = ScoutFanOut::over(group_socket?, ask, refused);
        Ok(Self { driver })
    }

    /// The same sockets for a scout a program asks for, which does not need the group socket:
    /// upstream's `scout` receives on its per-interface sockets alone
    /// (`zenoh/src/api/scouting.rs` @ `Runtime::bind_ucast_port(iface, multicast_ttl).ok()`), so a
    /// group that cannot be joined costs it nothing, and a scout with no socket at all is a scout
    /// that finds nobody and is not an error (`ScoutInner { scout_task: None }`). `None` is that.
    pub async fn bind_for_scout(plan: &ScoutingPlan, policy: &SessionPolicy) -> Option<Self> {
        let (group_socket, ask, refused) = Self::sockets(plan, policy).await;
        ScoutFanOut::over_optional(group_socket.ok(), ask, refused)
            .map(|(driver, _shape)| Self { driver })
    }

    /// The group socket (bound and joined, or the error that kept it from being) and the ask
    /// sockets of `plan`, with the addresses that refused, each opened under `policy`, the
    /// snapshot of the node that scouts.
    async fn sockets(
        plan: &ScoutingPlan,
        policy: &SessionPolicy,
    ) -> (
        io::Result<UdpDriver>,
        Vec<UdpDriver>,
        Vec<(IpAddr, io::Error)>,
    ) {
        let group = plan.group;
        // The addresses the config's interface text names, resolved before any socket exists.
        let named = plan
            .interface
            .as_deref()
            .map(named_interface_addresses)
            .unwrap_or_default();
        let join = group_join_interface(plan, &named);
        let config = group_socket_config(plan, join.as_deref(), policy);
        let group_socket = UdpDriver::bind_scouting_group(group, plan.port, config).await;
        if let Ok(socket) = &group_socket {
            join_beyond_the_first(socket, group, &named);
        }
        // Where the Scout leaves from: every interface that can carry multicast when the
        // config names none, and the addresses its text names when it does, as upstream's
        // `get_interfaces` resolves them.
        // A walk that found no interface asks on the wildcard only under the node's
        // `scout-wildcard-ask` policy, as zenoh's scout takes `[::]` and zenoh-pico's finds nobody.
        let walked = match plan.interface {
            Some(_) => Some(named),
            None => scout_interface_addresses(),
        };
        let wildcard = asks_on_the_wildcard(walked.as_deref(), policy.scout_wildcard_ask());
        let locals = walked.unwrap_or_default();
        let (ask, refused) =
            bind_scout_sockets(group, plan.port, &locals, plan.ttl, policy, wildcard).await;
        (group_socket, ask, refused)
    }

    /// Scout until `intents` has no receiver, posting a `DialIntent` for every responder the
    /// plan's policy admits, AS EACH ANSWERS. `zid` is this node's own wire zid: it is what the
    /// Scout announces and what the policy's tie-break compares against.
    ///
    /// The cadence is upstream's: one Scout, then the answers to it for a window of one second,
    /// the next window twice as long, and so on up to eight (`orchestrator.rs` @
    /// `const SCOUT_INITIAL_PERIOD: Duration`). An answer is acted on when the window takes it
    /// and not when its window ends: the window's record hands each Hello over as it records it,
    /// so a node that answers at once is dialled at once, which is what keeps a scouted open as
    /// quick as one that was told where to connect.
    ///
    /// Returns when the receiver is gone (the session is closing) or the scouting link is lost.
    pub async fn autoconnect(self, plan: &ScoutingPlan, zid: &[u8], intents: &DialIntentSender) {
        let policy =
            AutoConnect::with_strategies(Zid::from_slice(zid), plan.matcher, plan.strategies);
        // One intent for a responder in a window, and a window later another: a peer that went
        // away is dialled again the next time it answers.
        let mut posted = BTreeSet::new();
        let mut current = 0;
        // The node's own zid names it as the asker, which is what a wz responder's self-echo
        // gate compares (`wz_session_core::scout_responder`); bytes that are no zid ask as
        // nobody.
        let asker = SessionZid::new(zid).ok();
        self.scout_each(
            plan.what(),
            asker,
            TokioTime::new(),
            |Delivery { hello, window }| {
                if window != current {
                    current = window;
                    posted.clear();
                }
                // A node does not dial itself: its own Scout may come back through the group.
                if asker == Some(hello.zid) || !posted.insert(hello.zid.to_vec()) {
                    return true;
                }
                match autoconnect_verdict(&policy, hello) {
                    AutoconnectVerdict::Dial(intent) => intents.send(intent).is_ok(),
                    _ => true,
                }
            },
        )
        .await;
    }

    /// Scout for the roles `what` names until `each` declines, handing it every Hello as the
    /// window it answers gathers it, in the order they arrive.
    ///
    /// The cadence is the one [`Self::autoconnect`] describes, and it is upstream's for a scout a
    /// program asks for as well as for a node that looks for its peers
    /// (`zenoh/src/net/runtime/orchestrator.rs` @ `pub(crate) async fn scout<Fut, F>(`): one Scout
    /// and then the answers to it, windows of one second doubling to eight, for as long as it is
    /// asked to. A responder that answers in every window is handed over in every window, and
    /// nothing here dedupes: that is the caller's to decide. A Hello whose role `what` did not ask
    /// for is dropped, as upstream's receive loop drops it (`matcher.matches(hello.whatami)`).
    ///
    /// Returns when `each` declines or the scouting link is lost; the caller stops a scout that
    /// has no end of its own by dropping the future.
    ///
    /// `asker` is the zid each Scout names, `None` for a Scout that names nobody. `clock` times
    /// the windows.
    pub async fn scout_each(
        mut self,
        what: u8,
        asker: Option<SessionZid>,
        clock: TokioTime,
        each: impl FnMut(Delivery<'_>) -> bool,
    ) {
        scout_windows(&mut self.driver, what, asker, &clock, each).await;
    }
}

/// [`ScoutLink::scout_each`] over any link: window after window until `each` declines or the link
/// is lost.
///
/// A window whose Scout could not leave by any socket is waited out before the next asks, as
/// upstream sleeps its delay whether or not its sends went out
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `tokio::time::sleep(delay).await;`): a node whose
/// network is down asks again at the same cadence, and not as fast as its sends fail.
async fn scout_windows<D: LinkDriver>(
    driver: &mut D,
    what: u8,
    asker: Option<SessionZid>,
    clock: &TokioTime,
    mut each: impl FnMut(Delivery<'_>) -> bool,
) {
    // Told when `each` declines, so the window it declined in is let go of at once.
    let declined = Notify::new();
    let mut window_ms = SCOUT_INITIAL_PERIOD_MS;
    let mut window = 0u64;
    loop {
        let ends = clock.now_monotonic_ms().saturating_add(window_ms);
        let mut scout = ScoutWindow::new(ScoutParams {
            what,
            zid: asker,
            timeout_ms: window_ms,
            // The survey arm: every responder of the window, not the first (upstream's
            // callback returns `Loop::Continue` always).
            exit_on_first: false,
        });
        let mut record = Handing::new(what, window, &mut each, &declined);
        let outcome = tokio::select! {
            outcome = drive_window(
                driver,
                &mut scout,
                &mut record,
                clock,
                None,
                SCOUT_TICK_MS,
            ) => outcome,
            () = declined.notified() => return,
        };
        if record.declined() || matches!(outcome, Some(ScoutOutcome::LinkLost(_))) {
            return;
        }
        let left = ends.saturating_sub(clock.now_monotonic_ms());
        if left > 0 {
            clock.sleep(left).await;
        }
        window_ms = (window_ms * 2).min(SCOUT_MAX_PERIOD_MS);
        window += 1;
    }
}

/// A Hello a scout hands over, lent where the window's record keeps it, and the window it
/// answered: windows are numbered from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Delivery<'a> {
    /// What the responder said of itself.
    pub hello: &'a ScoutedHello,
    /// The window it answered.
    pub window: u64,
}

/// The record of one window of [`ScoutLink::scout_each`]: every Hello the window takes, each
/// handed over as the window takes it, until the caller declines.
struct Handing<'e, F> {
    hellos: HelloList,
    what: u8,
    window: u64,
    handed: usize,
    each: &'e mut F,
    /// Told once `each` has declined.
    told: &'e Notify,
    declined: bool,
}

impl<'e, F: FnMut(Delivery<'_>) -> bool> Handing<'e, F> {
    /// A record of window `window` that hands `each` the Hellos of the roles `what` names, and
    /// tells `told` when `each` declines.
    fn new(what: u8, window: u64, each: &'e mut F, told: &'e Notify) -> Self {
        Self {
            hellos: HelloList::new(),
            what,
            window,
            handed: 0,
            each,
            told,
            declined: false,
        }
    }

    /// Whether `each` declined: nothing is handed over after that.
    fn declined(&self) -> bool {
        self.declined
    }
}

impl<F: FnMut(Delivery<'_>) -> bool> HelloRecord for Handing<'_, F> {
    fn stage(&mut self, bytes: &[u8], exit_on_first: bool) -> bool {
        self.hellos.stage(bytes, exit_on_first)
    }

    fn commit(&mut self) {
        self.hellos.commit();
        if !self.declined
            && !hand_over(
                &self.hellos,
                self.what,
                self.window,
                &mut self.handed,
                self.each,
            )
        {
            self.declined = true;
            self.told.notify_one();
        }
    }
}

/// Hand `each` the Hellos of this window that it has not been handed, in arrival order, and drop
/// those of a role `what` did not ask for. `false` when `each` declined.
fn hand_over(
    hellos: &HelloList,
    what: u8,
    window: u64,
    handed: &mut usize,
    each: &mut impl FnMut(Delivery<'_>) -> bool,
) -> bool {
    for hello in hellos.hellos().iter().skip(*handed) {
        *handed += 1;
        if what & hello.whatami.to_api() == 0 {
            continue;
        }
        if !each(Delivery { hello, window }) {
            return false;
        }
    }
    true
}

/// A running scout a program asked for: a thread that scouts until this is dropped.
///
/// Dropping it stops the scout and waits for the thread, so no callback runs once the drop has
/// returned; upstream waits for its task for up to ten seconds in the same place
/// (`zenoh/src/api/scouting.rs` @ `terminate(Duration::from_secs(10))`).
pub struct ScoutStream {
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ScoutStream {
    /// Scout on `plan` for the roles `what` names, handing every Hello to `each` on the scout's
    /// own thread. A plan that no socket can carry is a scout that finds nobody, and not an error.
    ///
    /// Each Scout names no asker: upstream's scout a program asks for writes `zid: None`
    /// whatever its config states (`zenoh/src/net/runtime/orchestrator.rs` @ `zid: None,`, in
    /// `pub(crate) async fn scout`).
    ///
    /// `policy` is the snapshot the scout's creator resolved, which its sockets are opened under.
    pub fn start(
        plan: ScoutingPlan,
        policy: SessionPolicy,
        what: u8,
        mut each: impl FnMut(&ScoutedHello) + Send + 'static,
    ) -> io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()?;
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        // Taken on the caller's thread: the scout's thread scouts inside it.
        let caller = CallerSpan::current();
        static SCOUT: ThreadRole = ThreadRole::new("zext-scout");
        let thread = SCOUT.builder().spawn(move || {
            runtime.block_on(caller.carry(async move {
                let Some(link) = ScoutLink::bind_for_scout(&plan, &policy).await else {
                    return;
                };
                tokio::select! {
                    _ = link.scout_each(what, None, TokioTime::new(), |delivery| {
                        each(delivery.hello);
                        true
                    }) => {}
                    _ = stopped => {}
                }
            }));
        })?;
        Ok(Self {
            stop: Some(stop),
            thread: Some(thread),
        })
    }
}

/// Scout on `plan` for the roles `what` names for `budget_ms` of `clock`, handing every Hello to
/// `each` on the caller's thread as it arrives, and return once the budget has passed, with no
/// call of `each` after that: the scout a program starts and waits on, as zenoh-c's `z_scout`
/// starts upstream's scout and sleeps its timeout before it lets the scout go (zenoh-c
/// `src/scouting.rs` @ `tokio::time::sleep(std::time::Duration::from_millis(timeout)).await;`).
/// The cadence and the Hellos handed over are [`ScoutLink::scout_each`]'s, and each Scout names
/// no asker, as [`ScoutStream::start`]'s.
///
/// A plan no socket can carry finds nobody for the whole budget, as upstream's scout with no socket
/// is one with no task, whose timeout the caller still sleeps; a scout whose link is lost waits out
/// the rest of it the same way. The error is a runtime that could not be built.
///
/// `policy` is the snapshot the scout's creator resolved, which its sockets are opened under.
pub fn scout_for(
    plan: &ScoutingPlan,
    policy: &SessionPolicy,
    what: u8,
    clock: TokioTime,
    budget_ms: u64,
    mut each: impl FnMut(&ScoutedHello),
) -> io::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    runtime.block_on(whole_budget(&clock, budget_ms, async {
        if let Some(link) = ScoutLink::bind_for_scout(plan, policy).await {
            link.scout_each(what, None, clock, |delivery| {
                each(delivery.hello);
                true
            })
            .await;
        }
    }));
    Ok(())
}

/// Run `scout` until `budget_ms` of `clock` have passed, and wait out what is left of them where
/// it ends before.
async fn whole_budget(clock: &TokioTime, budget_ms: u64, scout: impl Future<Output = ()>) {
    let scout = async {
        scout.await;
        std::future::pending::<()>().await
    };
    let _ = wz_runtime_tokio::runtime_impl::timeout_on(clock, budget_ms, scout).await;
}

impl Drop for ScoutStream {
    fn drop(&mut self) {
        // The receiver of the stop completes when its sender goes.
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_runtime_tokio::session_glue::WhatAmI as Role;
    use wz_runtime_tokio::zenoh_config::ZenohNodeConfig;
    use wz_session_core::link::{LinkEvent, TxFrame};
    use wz_session_core::reliability::Reliability;

    fn resolved(node: &ZenohNodeConfig, role: Role) -> ScoutingPlan {
        ScoutingPlan::resolve(node, role)
            .expect("the config resolves")
            .expect("scouting is on")
    }

    /// A scout a program waits on returns once its budget has passed, and not before: one that
    /// asks on, and one that ended at once, as where no socket carries its plan or its link is
    /// lost. Upstream's caller sleeps the whole timeout whatever its scout finds. Turned red by a
    /// scout that returns when it ends, or by one its budget does not end.
    #[tokio::test(start_paused = true)]
    async fn a_scout_for_a_budget_returns_once_the_budget_has_passed() {
        let clock = TokioTime::new();
        let mut link = NoRoute {
            clock,
            asked_at: Vec::new(),
            allowed: 1,
        };
        let begun = clock.now_monotonic_ms();
        whole_budget(
            &clock,
            150,
            scout_windows(&mut link, 1, None, &clock, |_| true),
        )
        .await;
        let asked_on = clock.now_monotonic_ms();
        whole_budget(&clock, 150, async {}).await;
        let ended_at_once = clock.now_monotonic_ms();
        assert_eq!(link.asked_at.len(), 1, "CONTROL: the first scout asked");
        assert_eq!(
            (asked_on - begun, ended_at_once - asked_on),
            (150, 150),
            "each takes its budget whole"
        );
    }

    /// A link whose every send fails at once, as a host with no multicast route answers, and which
    /// nothing arrives on. It refuses to be asked more often than `allowed`.
    struct NoRoute {
        clock: TokioTime,
        asked_at: Vec<u64>,
        allowed: usize,
    }

    impl LinkDriver for NoRoute {
        async fn open(&mut self) -> io::Result<()> {
            Ok(())
        }

        async fn send(&mut self, _: &TxFrame<'_>, _: Reliability) -> io::Result<()> {
            self.asked_at.push(self.clock.now_monotonic_ms());
            assert!(
                self.asked_at.len() <= self.allowed,
                "a scout whose sends fail asked at {:?}",
                self.asked_at
            );
            Err(io::Error::from(io::ErrorKind::NetworkUnreachable))
        }

        async fn close(&mut self) -> io::Result<()> {
            Ok(())
        }

        async fn poll_event(&mut self) -> LinkEvent {
            std::future::pending().await
        }
    }

    /// A scout whose Scouts cannot leave keeps the cadence of one whose Scouts do: it asks at 0, 1
    /// and 3 seconds. Turned red by a scout that opens its next window the moment a send failed,
    /// which asks without end.
    #[tokio::test(start_paused = true)]
    async fn a_scout_that_cannot_send_asks_again_at_its_own_cadence() {
        let clock = TokioTime::new();
        let mut link = NoRoute {
            clock,
            asked_at: Vec::new(),
            allowed: 3,
        };
        let scout = scout_windows(&mut link, 1, None, &clock, |_| true);
        let ended = tokio::time::timeout(std::time::Duration::from_millis(6_500), scout).await;
        assert!(ended.is_err(), "a failed send does not end the scout");
        assert_eq!(link.asked_at.len(), 3, "{:?}", link.asked_at);
        for (asked, due) in link.asked_at.iter().zip([0, 1_000, 3_000]) {
            assert!(
                (due..due + 100).contains(asked),
                "asked at {asked} ms, due at {due}"
            );
        }
    }

    /// An address literal named as the interface is that address, of either family and whether or
    /// not this host holds it, and an IPv6 group is joined on interface 0 whatever interface is
    /// named while an IPv4 group is joined on the IPv4 addresses the text names, and on none when
    /// it names only an IPv6 one (upstream warns that it cannot join an IPv4 group there).
    #[test]
    fn an_address_literal_is_the_interface_and_an_ipv6_group_is_joined_on_interface_zero() {
        for text in ["192.0.2.7", "fd7a:115c:a1e0::1", " ::1 "] {
            let expected: IpAddr = text.trim().parse().expect("a literal");
            assert_eq!(
                named_interface_addresses(text),
                vec![expected],
                "`{text}` is the address it spells"
            );
        }
        let mut node = ZenohNodeConfig::default();
        node.scout_multicast_interface = Some(String::from("fd7a:115c:a1e0::1"));
        node.scout_multicast_address = Some(String::from("[ff05::232]:7511"));
        let v6 = resolved(&node, Role::Peer);
        let named = named_interface_addresses("fd7a:115c:a1e0::1");
        assert_eq!(
            group_join_interface(&v6, &named),
            None,
            "an IPv6 group joins on interface 0"
        );
        node.scout_multicast_address = Some(String::from("224.0.0.231:7511"));
        let v4 = resolved(&node, Role::Peer);
        assert_eq!(
            group_join_interface(&v4, &named),
            None,
            "an IPv4 group has nothing to join on when the text names only an IPv6 address"
        );
    }

    /// A list names several addresses, and an IPv4 group is joined on the IPv4 ones: the bind
    /// takes the first, which the config reads as an address literal, and the rest are joined
    /// after it.
    #[test]
    fn an_ipv4_group_is_joined_on_the_first_ipv4_address_of_a_list() {
        let mut node = ZenohNodeConfig::default();
        node.scout_multicast_interface = Some(String::from("fd7a::1, 192.0.2.7, 198.51.100.9"));
        node.scout_multicast_address = Some(String::from("224.0.0.231:7511"));
        let plan = resolved(&node, Role::Peer);
        let named = named_interface_addresses(plan.interface.as_deref().expect("named"));
        assert_eq!(
            named,
            vec![
                "fd7a::1".parse::<IpAddr>().unwrap(),
                "192.0.2.7".parse().unwrap(),
                "198.51.100.9".parse().unwrap()
            ]
        );
        assert_eq!(
            group_join_interface(&plan, &named).as_deref(),
            Some("192.0.2.7"),
            "the first IPv4 address of the list is the bind's"
        );
    }

    /// A node's scouting group socket is opened under the node's snapshot and not the build's:
    /// each value of `multicast-loopback` that sets the socket is selected where the domain
    /// allows it and reaches the socket's config, beside the plan's hop limit and the interface
    /// the group is joined on.
    #[test]
    fn a_group_socket_is_opened_under_the_nodes_snapshot() {
        use wz_runtime_tokio::policy::MulticastLoopback;
        let mut plan = ScoutingPlan::for_scout(&ZenohNodeConfig::default(), 2).expect("a plan");
        plan.ttl = Some(4);
        for value in [MulticastLoopback::On, MulticastLoopback::Off] {
            let mut policy = SessionPolicy::defaults();
            if policy.select_multicast_loopback(value).is_err() {
                continue;
            }
            let config = group_socket_config(&plan, Some("lo"), &policy);
            assert_eq!(config.loopback, value);
            assert_eq!((config.iface, config.ttl), (Some("lo"), Some(4)));
        }
    }

    /// A Hello datagram from the node whose zid is the one byte `zid`, of the wire role `role`
    /// (`0b11` names none), advertising no locator.
    fn hello_bytes(zid: u8, role: u8) -> Vec<u8> {
        // [S_MID_HELLO][version][cbyte: role, a zid of one byte][zid]
        vec![0x02, 0x09, role & 0x03, zid]
    }

    /// A window's record hands each Hello over once, as the window takes it, in arrival order,
    /// and leaves out one whose role was not asked for. One that names no role is no Hello, so the
    /// window does not take it. Turned red by a record that hands a Hello over twice, that takes a
    /// Hello of no role, or that hands over a role no one asked for.
    #[test]
    fn a_window_hands_each_hello_over_once_and_only_of_the_roles_asked_for() {
        const PEER: u8 = 0b01;
        const ROUTER: u8 = 0b00;
        const NONE: u8 = 0b11;
        let told = Notify::new();
        let mut got = Vec::new();
        let mut each = |delivery: Delivery<'_>| {
            got.push((delivery.hello.zid[0], delivery.window));
            true
        };
        let mut record = Handing::new(2, 7, &mut each, &told);
        for (zid, role) in [(1, PEER), (2, ROUTER), (3, NONE), (4, PEER)] {
            let taken = record.stage(&hello_bytes(zid, role), false);
            assert_eq!(taken, role != NONE, "Hello {zid}");
            if taken {
                record.commit();
            }
        }
        assert!(!record.declined());
        assert_eq!(
            record.hellos.hellos().len(),
            3,
            "every Hello of a role is recorded"
        );
        drop(record);
        assert_eq!(got, vec![(1, 7), (4, 7)], "once each, and the peers only");
    }

    /// A caller that declines is handed nothing more, and the window is told to end. Turned red by
    /// a record that keeps handing Hellos over after the caller declined, or ends no window.
    #[tokio::test]
    async fn a_caller_that_declines_ends_the_window() {
        let told = Notify::new();
        let mut calls = 0;
        let mut declines = |_: Delivery<'_>| {
            calls += 1;
            false
        };
        let mut record = Handing::new(2, 0, &mut declines, &told);
        for zid in [5, 6] {
            assert!(record.stage(&hello_bytes(zid, 0b01), false));
            record.commit();
        }
        assert!(record.declined());
        drop(record);
        assert_eq!(calls, 1, "nothing is handed over after the caller declined");
        assert!(
            tokio::time::timeout(std::time::Duration::ZERO, told.notified())
                .await
                .is_ok(),
            "the window is told the caller declined"
        );
    }
}
