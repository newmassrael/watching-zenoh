// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311kh — matching-listener session surface (zenoh-pico
//! `Z_FEATURE_MATCHING` parity: `z_publisher_declare_matching_listener`
//! / the querier form): the callback counterpart of the polling
//! [`Publisher::get_matching_status`](super::Publisher::get_matching_status)
//! / [`Querier::get_matching_status`](super::Querier::get_matching_status).
//! The callback fires on every matching-status TRANSITION caused by an
//! inbound remote `Declare(Decl*/Undecl*)` — never on registration (pico
//! transition-only; `get_matching_status` remains the poll for the
//! current value).
//!
//! The watch state lives in the wz-session-core registries
//! (`RemoteSubscriberRegistry` / `RemoteQueryableRegistry` matching
//! watch lists, re-evaluated at the declare dispatch); this module is
//! the handle + the typed feature-off reject.

use super::*;

/// R311kz — the type-erased user callback a matching listener's
/// deferred cell holds: erased at registration so the
/// [`MatchingListener`] handle has a nameable cell type.
#[cfg(all(
    feature = "session-matching",
    any(feature = "declare-subscriber", feature = "declare-queryable")
))]
pub(super) type BoxedMatchingCallback = Box<dyn FnMut(MatchingStatus) + Send + 'static>;

/// R311kz — the per-listener deferred-fire cell (take-call-restore;
/// see [`wz_session_core::deferred_fire`]). The registry-installed
/// sink stages fires against it; [`MatchingListener::undeclare`] kills
/// it so a staged-but-undrained fire is suppressed and self-undeclare
/// from inside the callback is safe.
#[cfg(all(
    feature = "session-matching",
    any(feature = "declare-subscriber", feature = "declare-queryable")
))]
pub(super) type MatchingListenerCell<R> =
    wz_session_core::deferred_fire::DeferredListenerCell<R, BoxedMatchingCallback>;

/// Which observer registry a [`MatchingListener`]'s watch lives in.
/// Publisher listeners watch remote SUBSCRIBERS; querier listeners watch
/// remote QUERYABLES — the same split as the two `get_matching_status`
/// consults.
///
/// R311kk — each variant is gated on the features that can CONSTRUCT it
/// (the `declare_matching_listener` arm that returns the handle): under
/// a subset where a registry is off, its variant is uninhabitable
/// rather than dead code (the C1j/C4c deny-warnings lanes reject a
/// never-constructed variant). With both off the enum is empty and
/// [`MatchingListener::undeclare`]'s match is the zero-arm match on an
/// uninhabited type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MatchingScope {
    #[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
    RemoteSubscribers,
    #[cfg(all(feature = "session-matching", feature = "declare-queryable"))]
    RemoteQueryables,
}

/// Live matching-listener registration. Returned by
/// [`Publisher::declare_matching_listener`](super::Publisher::declare_matching_listener)
/// / [`Querier::declare_matching_listener`](super::Querier::declare_matching_listener);
/// the callback keeps firing on status transitions until
/// [`undeclare`](Self::undeclare) (pico
/// `_z_matching_listener_undeclare`). Explicit undeclare only — no Drop
/// hook, consistent with the other wz handles (a dropped handle leaves
/// the watch installed, exactly as a dropped pico listener struct whose
/// owner never called undeclare).
pub struct MatchingListener<R: SessionRuntime = TokioRuntime, T: TimeSource = TokioTime> {
    pub(super) session: Session<R, T, Unicast>,
    pub(super) id: u64,
    pub(super) scope: MatchingScope,
    /// R311kz — the deferred-fire cell holding the user callback (the
    /// registry sink only stages; the drive loop's drain fires through
    /// this cell outside the observer lock). Gated like the scope
    /// variants' union: the field exists iff a listener can be
    /// constructed.
    #[cfg(all(
        feature = "session-matching",
        any(feature = "declare-subscriber", feature = "declare-queryable")
    ))]
    pub(super) cell: MatchingListenerCell<R>,
    /// R311y771 — the id of the `Interest` this listener's declare emitted to
    /// ask the peer for the declarations the watch is fed by, so
    /// [`undeclare`](Self::undeclare) can terminate it with the matching
    /// `Interest(Final)`.
    ///
    /// A SEPARATE id space from the handle's `id` field, which is the registry's
    /// watch-list slot and never leaves the process. Reusing the watch id on
    /// the wire would collide with the session's own interest counter (both
    /// start low and count up) and retract somebody else's interest —
    /// `alloc_next_interest_id` is the only issuer of the wire id.
    ///
    /// Gated with the emit itself: without `declare-interest` no Interest was
    /// sent, so there is no id to hold and nothing to Final.
    #[cfg(all(
        feature = "session-matching",
        feature = "declare-interest",
        any(feature = "declare-subscriber", feature = "declare-queryable")
    ))]
    pub(super) interest_id: u64,
}

impl<R: SessionRuntime, T: TimeSource> MatchingListener<R, T> {
    /// R311y771 — the wire id of the `Interest` this listener declared, the
    /// one [`undeclare`](Self::undeclare) retracts. Mirrors
    /// `LivelinessSubscriber::interest_id`.
    ///
    /// Public because it is the only handle on a per-listener piece of PEER
    /// state: a caller correlating an inbound `interest_id`-tagged
    /// `Declare(DeclFinal)` — the terminator of the CURRENT-mode replay this
    /// interest requested — has nothing else to match it against.
    #[cfg(all(
        feature = "session-matching",
        feature = "declare-interest",
        any(feature = "declare-subscriber", feature = "declare-queryable")
    ))]
    pub fn interest_id(&self) -> u64 {
        self.interest_id
    }

    /// Remove the watch — the callback will not fire again. Returns
    /// whether a watch was removed (`false` = already removed, e.g. a
    /// clone of the underlying session undeclared it first).
    ///
    /// R311kz — kills the deferred cell FIRST, so a fire staged before
    /// this call but not yet drained is suppressed (the callback never
    /// observes a post-undeclare transition), then unregisters the
    /// watch under the observer lock. Callable from INSIDE the
    /// listener's own callback (the take-call-restore cell makes
    /// self-undeclare deadlock-free).
    pub fn undeclare(self) -> bool {
        // R311g1 / R311kk — bind the handle state unconditionally: under
        // a feature subset where both registry variants are cfg-off (e.g.
        // the C1j handshake-only lane) the zero-arm match below reads
        // neither field and the deny-warnings build would reject them.
        let _ = (&self.session, self.id);
        #[cfg(all(
            feature = "session-matching",
            any(feature = "declare-subscriber", feature = "declare-queryable")
        ))]
        self.cell.kill();
        // R311y771 — retract the Interest the declare emitted, BEFORE the
        // watch comes off. Ordering matters in one direction only: a
        // declaration that races in after the Final but before the
        // unregister lands on a watch that is still installed and fires a
        // legitimate transition, whereas the reverse order would leave a
        // window in which the peer is still streaming into a registry no
        // watch reads — the same leak the missing Final would be permanently.
        //
        // No error channel: `undeclare` answers "was a watch removed", and a
        // transport already down cannot be told about the retract anyway —
        // the peer's interest table dies with the session. This mirrors
        // `send_interest_final`'s own F2 contract.
        #[cfg(all(
            feature = "session-matching",
            feature = "declare-interest",
            any(feature = "declare-subscriber", feature = "declare-queryable")
        ))]
        let _ = self.session.actions().send_interest_final(self.interest_id);
        // Each arm rides its variant's gate (see [`MatchingScope`]); a
        // variant that cannot be constructed has no arm, and with both
        // off this is the zero-arm match on an uninhabited enum.
        match self.scope {
            #[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
            MatchingScope::RemoteSubscribers => R::with_mutex_mut(self.session.observer(), |obs| {
                obs.with_app(|app| app.remote_subscribers.undeclare_matching_listener(self.id))
            }),
            #[cfg(all(feature = "session-matching", feature = "declare-queryable"))]
            MatchingScope::RemoteQueryables => R::with_mutex_mut(self.session.observer(), |obs| {
                obs.with_app(|app| app.remote_queryables.undeclare_matching_listener(self.id))
            }),
        }
    }
}

/// What tells that the callback of a [`MatchingListenerRow`] has been let go of: set once its
/// drop has run, so a wait that finds it set finds a drop that is over.
#[cfg(all(
    feature = "session-matching",
    any(feature = "declare-subscriber", feature = "declare-queryable")
))]
#[derive(Debug, Default)]
pub(super) struct LetGo {
    done: std::sync::Mutex<bool>,
    told: std::sync::Condvar,
    /// Whether a wait has begun, read by a test that must hold a call until the wait for it runs.
    #[cfg(test)]
    waited: std::sync::atomic::AtomicBool,
}

#[cfg(all(
    feature = "session-matching",
    any(feature = "declare-subscriber", feature = "declare-queryable")
))]
impl LetGo {
    fn tell(&self) {
        *self
            .done
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        self.told.notify_all();
    }

    fn wait(&self) {
        let mut done = self
            .done
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        #[cfg(test)]
        self.waited.store(true, std::sync::atomic::Ordering::SeqCst);
        while !*done {
            done = self
                .told
                .wait(done)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    /// Whether a wait for the callback has begun.
    #[cfg(test)]
    pub(super) fn waited_on(&self) -> bool {
        self.waited.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// Tells its [`LetGo`] as it drops.
#[cfg(all(
    feature = "session-matching",
    any(feature = "declare-subscriber", feature = "declare-queryable")
))]
struct TellsOnDrop(Arc<LetGo>);

#[cfg(all(
    feature = "session-matching",
    any(feature = "declare-subscriber", feature = "declare-queryable")
))]
impl Drop for TellsOnDrop {
    fn drop(&mut self) {
        self.0.tell();
    }
}

/// A row's callback and what tells when it has been let go of. Fields drop in the order they are
/// declared, so the telling comes after the callback's own drop.
#[cfg(all(
    feature = "session-matching",
    any(feature = "declare-subscriber", feature = "declare-queryable")
))]
struct Latched<F> {
    callback: F,
    _tells: TellsOnDrop,
}

#[cfg(all(
    feature = "session-matching",
    any(feature = "declare-subscriber", feature = "declare-queryable")
))]
impl<F: FnMut(MatchingStatus)> Latched<F> {
    fn call(&mut self, status: MatchingStatus) {
        (self.callback)(status);
    }
}

/// `callback` as a row holds it, and what tells when the row's cell has let it go.
#[cfg(all(
    feature = "session-matching",
    any(feature = "declare-subscriber", feature = "declare-queryable")
))]
pub(super) fn latched(
    callback: impl FnMut(MatchingStatus) + Send + 'static,
) -> (impl FnMut(MatchingStatus) + Send + 'static, Arc<LetGo>) {
    let let_go = Arc::new(LetGo::default());
    let mut latched = Latched {
        callback,
        _tells: TellsOnDrop(Arc::clone(&let_go)),
    };
    // A method call takes the whole value into the closure, the telling with the callback.
    (move |status| latched.call(status), let_go)
}

/// The row of a matching listener in the application half a session reaches, made by
/// [`Publisher::register_matching_row`](super::Publisher::register_matching_row) or
/// [`Querier::register_matching_row`](super::Querier::register_matching_row): the watch, its
/// callback's cell, and what tells when the callback has been let go of. Nothing on any link: each
/// link is asked by [`Session::announce_matching_row`].
///
/// The callback's calls run one at a time and in the order the watch's verdicts were staged, on
/// whichever thread drains them (the cell's turns). Dropping the row kills the cell, so a verdict
/// staged and not drained is not delivered, and takes the watch out of its table; a call running
/// on another thread keeps the callback until it returns, and the callback is let go of then.
/// [`Self::retire`] does the same and hands back what waits for that letting go, which a holder
/// that must free what the callback holds before it returns waits on unless the call is its own.
#[must_use = "a matching listener row takes its watch out of the table when it is dropped"]
#[non_exhaustive]
pub struct MatchingListenerRow<R: SessionRuntime = TokioRuntime> {
    observer: Arc<<R as Runtime>::Mutex<ApplicationLayerObserver>>,
    watch: u64,
    scope: MatchingScope,
    keyexpr: String,
    #[cfg(all(
        feature = "session-matching",
        any(feature = "declare-subscriber", feature = "declare-queryable")
    ))]
    cell: MatchingListenerCell<R>,
    #[cfg(all(
        feature = "session-matching",
        any(feature = "declare-subscriber", feature = "declare-queryable")
    ))]
    let_go: Arc<LetGo>,
}

impl<R: SessionRuntime> MatchingListenerRow<R> {
    #[cfg(all(
        feature = "session-matching",
        any(feature = "declare-subscriber", feature = "declare-queryable")
    ))]
    pub(super) fn new(
        observer: Arc<<R as Runtime>::Mutex<ApplicationLayerObserver>>,
        watch: u64,
        scope: MatchingScope,
        keyexpr: String,
        cell: MatchingListenerCell<R>,
        let_go: Arc<LetGo>,
    ) -> Self {
        Self {
            observer,
            watch,
            scope,
            keyexpr,
            cell,
            let_go,
        }
    }

    /// The key the watch is over: the publisher's or the querier's.
    pub fn keyexpr(&self) -> &str {
        &self.keyexpr
    }

    /// Take the row out as its drop does, and hand back what waits until its callback has been
    /// let go of.
    pub fn retire(self) -> MatchingRowRelease {
        #[cfg(all(
            feature = "session-matching",
            any(feature = "declare-subscriber", feature = "declare-queryable")
        ))]
        let release = MatchingRowRelease {
            let_go: Arc::clone(&self.let_go),
        };
        #[cfg(not(all(
            feature = "session-matching",
            any(feature = "declare-subscriber", feature = "declare-queryable")
        )))]
        let release = MatchingRowRelease {};
        drop(self);
        release
    }

    /// What the row's wait reads, for a test that holds a call until the wait runs.
    #[cfg(all(
        test,
        feature = "session-matching",
        any(feature = "declare-subscriber", feature = "declare-queryable")
    ))]
    pub(super) fn let_go(&self) -> Arc<LetGo> {
        Arc::clone(&self.let_go)
    }
}

impl<R: SessionRuntime> Drop for MatchingListenerRow<R> {
    fn drop(&mut self) {
        // Read in every build: without the registries the scope has no value and the match
        // below has no arm.
        let _ = (&self.observer, self.watch, &self.keyexpr);
        #[cfg(all(
            feature = "session-matching",
            any(feature = "declare-subscriber", feature = "declare-queryable")
        ))]
        self.cell.kill();
        let scope = self.scope;
        match scope {
            #[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
            MatchingScope::RemoteSubscribers => {
                R::with_mutex_mut(&*self.observer, |obs| {
                    obs.with_app(|app| {
                        app.remote_subscribers
                            .undeclare_matching_listener(self.watch)
                    })
                });
            }
            #[cfg(all(feature = "session-matching", feature = "declare-queryable"))]
            MatchingScope::RemoteQueryables => {
                R::with_mutex_mut(&*self.observer, |obs| {
                    obs.with_app(|app| {
                        app.remote_queryables
                            .undeclare_matching_listener(self.watch)
                    })
                });
            }
        }
    }
}

/// What waits until a retired [`MatchingListenerRow`]'s callback has been let go of: at once when
/// no call of it ran, else as the call running on another thread returns. A holder retiring the row
/// from inside a call of it, or of anything that call waits for, does not wait: the callback is let
/// go of as that call returns.
#[must_use = "a release that is not waited on frees nothing sooner"]
pub struct MatchingRowRelease {
    #[cfg(all(
        feature = "session-matching",
        any(feature = "declare-subscriber", feature = "declare-queryable")
    ))]
    let_go: Arc<LetGo>,
}

impl MatchingRowRelease {
    /// Wait until the callback has been let go of.
    pub fn wait(self) {
        #[cfg(all(
            feature = "session-matching",
            any(feature = "declare-subscriber", feature = "declare-queryable")
        ))]
        self.let_go.wait();
    }
}

/// What one link was asked for a [`MatchingListenerRow`]: an `Interest` in the declarations the
/// watch counts, whose drop sends the link its `Interest(Final)` and leaves the row registered. It
/// holds its session weakly: once the session is gone its peer has seen it close, which ended the
/// interest, and nothing is sent. A build without `declare-interest` asks nothing and sends
/// nothing. Made by [`Session::announce_matching_row`].
#[must_use = "a matching listener announcement ends its interest when it is dropped"]
#[non_exhaustive]
pub struct MatchingListenerAnnouncement<R: SessionRuntime = TokioRuntime, T: TimeSource = TokioTime>
{
    session: WeakSession<R, T, Unicast>,
    interest_id: u64,
}

impl<R: SessionRuntime, T: TimeSource> MatchingListenerAnnouncement<R, T> {
    /// The id of the `Interest` the link was sent (`0` where none was sent).
    pub fn interest_id(&self) -> u64 {
        self.interest_id
    }
}

impl<R: SessionRuntime, T: TimeSource> Drop for MatchingListenerAnnouncement<R, T> {
    fn drop(&mut self) {
        #[cfg(all(
            feature = "session-matching",
            feature = "declare-interest",
            any(feature = "declare-subscriber", feature = "declare-queryable")
        ))]
        if let Some(session) = self.session.upgrade() {
            let _ = session.actions().send_interest_final(self.interest_id);
        }
        #[cfg(not(all(
            feature = "session-matching",
            feature = "declare-interest",
            any(feature = "declare-subscriber", feature = "declare-queryable")
        )))]
        let _ = (&self.session, self.interest_id);
    }
}

impl<R: SessionRuntime, T: TimeSource> Session<R, T, Unicast> {
    /// Ask this session's link for the declarations `row` counts: an `Interest` in the
    /// subscribers (a publisher's row) or the queryables (a querier's) on the row's key, current
    /// and future, under an interest id of this session (the node's, when its links share one
    /// space), recorded for the reconnect replay and sent as one step, as
    /// [`Publisher::declare_matching_listener`](super::Publisher::declare_matching_listener)
    /// asks.
    ///
    /// What the link's peer declared before the row existed counts at once: this link's vote on
    /// the half's watches is cast from the rows it holds before anything is asked, as the
    /// registering session's own peer's was when the row was seeded. A peer that answers no
    /// `Interest` on a unicast link told this link everything it held as the link opened
    /// (`vendor/zenoh-pico/src/session/interest.c` @
    /// `return _Z_RES_OK;  // Nothing to do on unicast`), so without the vote a row registered
    /// after that push would not count it until the peer declared again. A vote that flips a
    /// watch stages its fire on the half's queue; the caller runs it, as a registration's. Refused with [`MatchingListenerError::IdsExhausted`] when no interest id is left and
    /// [`MatchingListenerError::Wire`] when the send fails; the row is left as it was. A build
    /// without `declare-interest` asks nothing; one without the registries refuses with
    /// [`MatchingListenerError::FeatureDisabled`].
    pub fn announce_matching_row(
        &self,
        row: &MatchingListenerRow<R>,
    ) -> Result<MatchingListenerAnnouncement<R, T>, MatchingListenerError> {
        #[cfg(all(
            feature = "session-matching",
            any(feature = "declare-subscriber", feature = "declare-queryable")
        ))]
        self.vote_held_declarations(row.scope);
        #[cfg(all(
            feature = "session-matching",
            feature = "declare-interest",
            any(feature = "declare-subscriber", feature = "declare-queryable")
        ))]
        {
            use wz_session_core::interest_build::InterestKinds;
            let interest_id = u64::from(
                self.actions()
                    .alloc_next_interest_id()
                    .ok_or(MatchingListenerError::IdsExhausted)?,
            );
            let keyexpr = Some(row.keyexpr());
            let scope = row.scope;
            let kinds = match scope {
                #[cfg(feature = "declare-subscriber")]
                MatchingScope::RemoteSubscribers => InterestKinds::SUBSCRIBERS,
                #[cfg(feature = "declare-queryable")]
                MatchingScope::RemoteQueryables => InterestKinds::QUERYABLES,
            };
            self.actions()
                .declare_matching_interest_recorded(
                    interest_id,
                    wz_session_core::session_actions::InterestAsk {
                        kinds,
                        current: true,
                        future: true,
                        aggregate: false,
                    },
                    /*keyexpr_mapping_id=*/ 0,
                    keyexpr,
                    || {
                        let interest = match scope {
                            #[cfg(feature = "declare-subscriber")]
                            MatchingScope::RemoteSubscribers => {
                                wz_session_core::interest_build::build_interest_subscribers(
                                    interest_id,
                                    /*current=*/ true,
                                    /*future=*/ true,
                                    /*keyexpr_mapping_id=*/ 0,
                                    keyexpr,
                                )
                            }
                            #[cfg(feature = "declare-queryable")]
                            MatchingScope::RemoteQueryables => {
                                wz_session_core::interest_build::build_interest_queryables(
                                    interest_id,
                                    /*current=*/ true,
                                    /*future=*/ true,
                                    /*keyexpr_mapping_id=*/ 0,
                                    keyexpr,
                                )
                            }
                        };
                        interest
                            .map_err(wz_session_core::send_wire_error::SendWireError::Codec)
                            .and_then(|interest| {
                                self.send_network_message(
                                    wz_session_core::network_message::NetworkMessage::Interest(
                                        interest,
                                    ),
                                    /*reliable=*/ true,
                                    /*express=*/ false,
                                )
                            })
                    },
                )
                .map_err(MatchingListenerError::Wire)?;
            Ok(MatchingListenerAnnouncement {
                session: self.downgrade(),
                interest_id,
            })
        }
        #[cfg(all(
            feature = "session-matching",
            not(feature = "declare-interest"),
            any(feature = "declare-subscriber", feature = "declare-queryable")
        ))]
        {
            let _ = row;
            Ok(MatchingListenerAnnouncement {
                session: self.downgrade(),
                interest_id: 0,
            })
        }
        #[cfg(not(all(
            feature = "session-matching",
            any(feature = "declare-subscriber", feature = "declare-queryable")
        )))]
        {
            let _ = row;
            Err(MatchingListenerError::FeatureDisabled)
        }
    }

    /// Cast this link's vote on every matching watch of `scope` in the half this session reaches,
    /// from the declarations its peer holds now, with the session's own entities as the local
    /// half: what a declaration arriving on this link would re-judge, judged without one. A watch
    /// whose verdict moves stages its fire; one already judged so fires nothing.
    #[cfg(all(
        feature = "session-matching",
        any(feature = "declare-subscriber", feature = "declare-queryable")
    ))]
    fn vote_held_declarations(&self, scope: MatchingScope) {
        R::with_mutex_mut(&self.observer, |observer| {
            observer.with_parts(|app, face| match scope {
                #[cfg(feature = "declare-subscriber")]
                MatchingScope::RemoteSubscribers => {
                    let subscribers = &*app.subscribers;
                    app.remote_subscribers
                        .reevaluate_matching(face.remote.subscribers(), &|c| {
                            c.matches_local(subscribers)
                        });
                }
                #[cfg(feature = "declare-queryable")]
                MatchingScope::RemoteQueryables => {
                    use wz_session_core::declare::queryable::QuerierCriterion;
                    #[cfg(feature = "query-queryable")]
                    let queryables = &*app.queryables;
                    #[cfg(feature = "query-queryable")]
                    let local = |c: &QuerierCriterion| c.matches_local(queryables);
                    // A build that keeps no queryable of the session's own has no local half, as
                    // a querier's watch is seeded (`querier.rs`).
                    #[cfg(not(feature = "query-queryable"))]
                    let local = |_: &QuerierCriterion| false;
                    app.remote_queryables
                        .reevaluate_matching(face.remote.queryables(), &local);
                }
            });
        });
    }
}

/// Typed reject from `declare_matching_listener`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchingListenerError {
    /// R311g1 signature-stability — the `session-matching` Cargo feature
    /// (or the registry feature the watch would live in:
    /// `declare-subscriber` for publishers, `declare-queryable` for
    /// queriers) is OFF in this build; no watch list exists to register
    /// into. The method signature stays visible so callers observe the
    /// build-time choice as a runtime reject instead of a missing symbol.
    FeatureDisabled,
    /// R311y771 — the Interest that asks the peer for the declarations this
    /// watch is FED BY could not be emitted, so no listener was registered.
    ///
    /// Surfaced rather than swallowed because the failure is invisible from
    /// the application's side: a listener whose Interest never reached a
    /// zenoh router is registered against a registry the router will never
    /// feed (`hat/router/pubsub.rs:120-125` gates propagation on the face's
    /// own interest), so it simply never fires — indistinguishable from
    /// "nothing matched yet".
    Wire(wz_session_core::send_wire_error::SendWireError),
    /// The session has handed out every `u32` interest id
    /// (`commons/zenoh-protocol/src/network/interest.rs` @
    /// `pub type InterestId = u32;`), so the Interest that would feed the
    /// watch was not emitted and no listener was registered, for the reason
    /// [`Self::Wire`] gives.
    IdsExhausted,
    /// The entity's keyexpr is longer than the
    /// [`MAX_KEYEXPR_BYTES`](wz_session_core::caps::MAX_KEYEXPR_BYTES) a watch holds in place,
    /// so no listener was registered and no Interest was emitted.
    KeyexprTooLong,
    /// The session holds as many matching listeners, of its publishers and its queriers
    /// together, as its `MAX_MATCHING_LISTENERS` allows, so no listener was registered and no
    /// Interest was emitted.
    TableFull,
}

impl core::fmt::Display for MatchingListenerError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::FeatureDisabled => f.write_str(
                "declare_matching_listener: the session-matching Cargo feature \
                 (or the backing declare-subscriber / declare-queryable \
                 registry feature) is OFF in this build (signature-stability \
                 contract — build-time choice observed as runtime reject)",
            ),
            Self::Wire(e) => write!(
                f,
                "declare_matching_listener: the backing Interest emit failed \
                 ({e}); no watch was registered",
            ),
            Self::IdsExhausted => f.write_str(
                "declare_matching_listener: the session has handed out every \
                 32-bit interest id; no watch was registered",
            ),
            Self::KeyexprTooLong => f.write_str(
                "declare_matching_listener: the keyexpr is longer than a watch \
                 holds; no watch was registered",
            ),
            Self::TableFull => f.write_str(
                "declare_matching_listener: the session holds as many matching \
                 listeners as its bound allows; no watch was registered",
            ),
        }
    }
}

impl core::error::Error for MatchingListenerError {}
