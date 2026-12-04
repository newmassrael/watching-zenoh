//
// Copyright (c) 2025 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/cancellation.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2).
use core::fmt;
use std::sync::Arc;
#[cfg(feature = "unstable")]
use std::{
    collections::HashMap,
    future::IntoFuture,
    ops::DerefMut,
    sync::{Mutex, OnceLock},
};

#[cfg(feature = "unstable")]
use futures::{future::BoxFuture, FutureExt};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
#[cfg(feature = "unstable")]
use zenoh_core::{Resolvable, Wait};
#[cfg(feature = "unstable")]
use zenoh_result::ZResult;
use zenoh_runtime::ZRuntime;

/// Run `operation`, which holds the thread it is called on while it works, as a call from a
/// future's `poll` should: on a worker of a multi-threaded runtime the worker gives its core,
/// and with it the driving of the runtime's timers and I/O, to another thread first.
///
/// An operation of the session resolves where it is polled (the future of a builder is
/// `Ready`), and a task that declares and undeclares in a loop never returns to its scheduler.
/// The worker that polls it is then the one that was to drive the timers, and every sleep of
/// the runtime waits for the loop to end. A thread that is not a worker of a multi-threaded
/// runtime (a program's own, or a single-threaded runtime's) just runs `operation`.
pub(crate) fn blocking<R>(operation: impl FnOnce() -> R) -> R {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(operation)
        }
        _ => operation(),
    }
}

/// [`blocking`] when `may_wait`, else `operation` as it is. The hand-off costs a few microseconds
/// a call (measured at 8 us on a task that yields between calls, against under 2 us for the
/// yield alone), which an operation that can wait for the engine repays and a publication that
/// never waits would not: only one with `CongestionControl::Block` can.
pub(crate) fn blocking_if<R>(may_wait: bool, operation: impl FnOnce() -> R) -> R {
    if may_wait {
        blocking(operation)
    } else {
        operation()
    }
}

/// A permit of a group, held by something whose end the group's wait is for. A group made as the
/// child of another ([`SyncGroup::child_of`]) has its notifiers hold a permit of the parent as
/// well, so that waiting for the parent waits for every notifier of its children.
#[zenoh_macros::pub_visibility_if_internal]
#[derive(Debug)]
#[allow(dead_code)]
pub(crate) struct SyncGroupNotifier(OwnedSemaphorePermit, Option<OwnedSemaphorePermit>);

#[zenoh_macros::pub_visibility_if_internal]
#[derive(Clone)]
pub(crate) struct SyncGroup {
    semaphore: Arc<Semaphore>,
    /// The group whose wait this one's notifiers also hold up, when it has one.
    parent: Option<Arc<Semaphore>>,
}

impl Default for SyncGroup {
    fn default() -> Self {
        Self {
            semaphore: Arc::new(Semaphore::new(SyncGroup::max_permits() as usize)),
            parent: None,
        }
    }
}
impl SyncGroup {
    fn max_permits() -> u32 {
        Semaphore::MAX_PERMITS.try_into().unwrap_or(u32::MAX)
    }

    /// A group of its own whose notifiers also belong to `parent`. Upstream's session keeps one
    /// group that every entity's callback is counted in (`callbacks_drop_sync_group`), which
    /// `Session::close().wait_callbacks()` waits for; the entity keeps the group it waits on
    /// itself, and the notifiers of that group are the session's as well.
    #[zenoh_macros::pub_visibility_if_internal]
    pub(crate) fn child_of(parent: &SyncGroup) -> Self {
        Self {
            parent: Some(parent.semaphore.clone()),
            ..Self::default()
        }
    }

    #[zenoh_macros::pub_visibility_if_internal]
    pub(crate) fn notifier(&self) -> Option<SyncGroupNotifier> {
        let own = self.semaphore.clone().try_acquire_owned().ok()?;
        let parent = match &self.parent {
            Some(parent) => Some(parent.clone().try_acquire_owned().ok()?),
            None => None,
        };
        Some(SyncGroupNotifier(own, parent))
    }

    pub(crate) fn close(&self) {
        self.semaphore.close();
    }

    pub(crate) fn num_active_notifiers(&self) -> usize {
        SyncGroup::max_permits() as usize - self.semaphore.available_permits()
    }

    #[zenoh_macros::pub_visibility_if_internal]
    pub(crate) fn wait(&self) {
        let s = self.semaphore.clone();
        let _p = ZRuntime::Application.block_in_place(s.acquire_many(Self::max_permits()));
        self.close();
    }

    #[zenoh_macros::pub_visibility_if_internal]
    pub(crate) async fn wait_async(&self) {
        let _p = self.semaphore.acquire_many(Self::max_permits()).await;
        self.close();
    }

    #[allow(dead_code)]
    pub(crate) fn is_closed(&self) -> bool {
        self.semaphore.is_closed()
    }
}
impl fmt::Debug for SyncGroup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncGroup")
            .field("notifiers", &self.num_active_notifiers())
            .finish()
    }
}

#[cfg(feature = "unstable")]
#[zenoh_macros::pub_visibility_if_internal]
pub(crate) type OnCancelHandlerId = usize;
#[cfg(feature = "unstable")]
struct OnCancelHandlers {
    handlers: HashMap<OnCancelHandlerId, Box<dyn FnOnce() -> ZResult<()> + Send + Sync>>,
    execution_finished_notifier: SyncGroupNotifier,
    next_handler_id: usize,
}

#[cfg(feature = "unstable")]
impl OnCancelHandlers {
    fn new(execution_finished_notifier: SyncGroupNotifier) -> Self {
        Self {
            handlers: HashMap::new(),
            execution_finished_notifier,
            next_handler_id: 0,
        }
    }

    fn add(
        &mut self,
        handler: impl FnOnce() -> ZResult<()> + Send + Sync + 'static,
    ) -> OnCancelHandlerId {
        let _ = self
            .handlers
            .insert(self.next_handler_id, Box::new(handler));
        self.next_handler_id += 1;
        self.next_handler_id - 1
    }

    fn remove(&mut self, id: OnCancelHandlerId) -> bool {
        self.handlers.remove(&id).is_some()
    }

    fn execute(self) -> (SyncGroupNotifier, ZResult<()>) {
        for (_, h) in self.handlers {
            if let Err(e) = (h)() {
                return (self.execution_finished_notifier, Err(e));
            }
        }
        (self.execution_finished_notifier, Ok(()))
    }

    fn num_handlers(&self) -> usize {
        self.handlers.len()
    }
}

/// A synchronization primitive that can be used to interrupt a get query.
///
/// # Examples
/// ```
/// # #[tokio::main]
/// # async fn main() {
///
/// let session = zenoh::open(zenoh::Config::default()).await.unwrap();
/// let mut n = 0;
/// let cancellation_token = zenoh::cancellation::CancellationToken::default();
/// let queryable = session
///     .get("key/expression")
///     .callback_mut(move |reply| {n += 1;})
///     .cancellation_token(cancellation_token.clone())
///     .await
///     .unwrap();
///
/// // this call will interrupt query, after it returns it is guaranteed that callback will no longer be called
/// cancellation_token.cancel().await;
///
/// # }
/// ```
#[zenoh_macros::unstable]
#[derive(Clone)]
pub struct CancellationToken {
    on_cancel_handlers: Arc<Mutex<Option<OnCancelHandlers>>>,
    sync_group: SyncGroup,
    cancel_result: Arc<OnceLock<ZResult<()>>>,
}

#[zenoh_macros::unstable]
impl Default for CancellationToken {
    fn default() -> Self {
        let sync_group = SyncGroup::default();
        let on_cancel_handlers = OnCancelHandlers::new(
            sync_group
                .notifier()
                .expect("Notifier should be valid if sync group is not closed"),
        );
        Self {
            on_cancel_handlers: Arc::new(Mutex::new(Some(on_cancel_handlers))),
            sync_group,
            cancel_result: Default::default(),
        }
    }
}

#[cfg(feature = "unstable")]
#[derive(Debug, Default)]
pub struct CancelResult(CancellationToken);

#[cfg(feature = "unstable")]
impl IntoFuture for CancelResult {
    type Output = ZResult<()>;

    type IntoFuture = BoxFuture<'static, ZResult<()>>;

    fn into_future(self) -> Self::IntoFuture {
        let v = self.0;
        let f = async move { v.cancel_inner_async().await };
        f.boxed()
    }
}

#[cfg(feature = "unstable")]
impl Resolvable for CancelResult {
    type To = ZResult<()>;
}

#[cfg(feature = "unstable")]
impl Wait for CancelResult {
    fn wait(self) -> Self::To {
        self.0.cancel_inner()
    }
}

#[cfg(feature = "unstable")]
impl CancellationToken {
    /// Interrupt all associated get queries.
    ///
    /// If the query callback is being executed, the call blocks until execution
    /// of callback is finished.
    ///
    /// Returns a future-like object that resolves to `ZResult<()>` in case of when awaited or when calling `.wait()`.
    /// In case of failure, some operations might not be cancelled.
    /// Once cancelled, all newly added get queries will cancel automatically.
    #[zenoh_macros::unstable_doc]
    pub fn cancel(&self) -> CancelResult {
        CancelResult(self.clone())
    }

    /// Returns true if token was cancelled. I.e. if [`CancellationToken::cancel`] was called.
    #[zenoh_macros::unstable_doc]
    pub fn is_cancelled(&self) -> bool {
        self.cancel_result.get().is_some()
    }

    fn add_on_cancel_handler_inner<F>(&self, on_cancel: F) -> Result<OnCancelHandlerId, F>
    where
        F: FnOnce() -> ZResult<()> + Send + Sync + 'static,
    {
        let mut lk = self.on_cancel_handlers.lock().unwrap();
        match lk.deref_mut() {
            Some(actions) => Ok(actions.add(on_cancel)),
            None => Err(on_cancel),
        }
    }

    #[zenoh_macros::pub_visibility_if_internal]
    /// Register a handler to be called once [`CancellationToken::cancel`] is called.
    /// If cancel is already invoked, will return passed handler as a error, otherwise
    /// an id, which can be used to unregister the handler.
    pub(crate) fn add_on_cancel_handler<F>(&self, on_cancel: F) -> Result<OnCancelHandlerId, F>
    where
        F: FnOnce() -> ZResult<()> + Send + Sync + 'static,
    {
        self.add_on_cancel_handler_inner(on_cancel)
    }

    #[zenoh_macros::pub_visibility_if_internal]
    pub(crate) fn notifier(&self) -> Option<SyncGroupNotifier> {
        self.sync_group.notifier()
    }

    #[zenoh_macros::pub_visibility_if_internal]
    pub(crate) fn remove_on_cancel_handler(&self, id: OnCancelHandlerId) -> bool {
        self.on_cancel_handlers
            .lock()
            .unwrap()
            .deref_mut()
            .as_mut()
            .map(|h| h.remove(id))
            .unwrap_or(false)
    }

    fn execute_on_cancel_handlers(&self) -> Option<&ZResult<()>> {
        let mut lk = self.on_cancel_handlers.lock().unwrap();
        if let Some(actions) = std::mem::take(lk.deref_mut()) {
            drop(lk);
            let (notifier, res) = actions.execute();
            let out = Some(self.cancel_result.get_or_init(|| res));
            drop(notifier);
            out
        } else {
            None
        }
    }

    fn cancel_inner(&self) -> ZResult<()> {
        if let Some(res) = self.execute_on_cancel_handlers() {
            match res {
                Ok(_) => self.sync_group.wait(),
                Err(_) => self.sync_group.close(),
            };
        } else {
            self.sync_group.wait();
        }
        // self.cancel_result is guaranteed to be set after this point
        if let Some(res) = self.cancel_result.get() {
            match res {
                Ok(_) => Ok(()),
                Err(e) => bail!("Cancel failed: {e}"),
            }
        } else {
            // normally should never happen
            bail!("Cancellation token invariant is broken")
        }
    }

    async fn cancel_inner_async(&self) -> ZResult<()> {
        if let Some(res) = self.execute_on_cancel_handlers() {
            match res {
                Ok(_) => self.sync_group.wait_async().await,
                Err(_) => self.sync_group.close(),
            };
        } else {
            self.sync_group.wait_async().await;
        }
        // self.cancel_result is guaranteed to be set after this point
        if let Some(res) = self.cancel_result.get() {
            match res {
                Ok(_) => Ok(()),
                Err(e) => bail!("Cancel failed: {e}"),
            }
        } else {
            // normally should never happen
            bail!("Cancellation token invariant is broken")
        }
    }
}

#[cfg(feature = "unstable")]
impl fmt::Debug for CancellationToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CancellationTokenInner")
            .field(
                "on_cancel_handlers",
                &self
                    .on_cancel_handlers
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|h| h.num_handlers())
                    .unwrap_or_default(),
            )
            .field("is_cancelled", &self.is_cancelled())
            .finish()
    }
}

#[cfg(feature = "unstable")]
pub trait CancellationTokenBuilderTrait {
    fn cancellation_token(self, cancellation_token: CancellationToken) -> Self;
}

#[cfg(feature = "unstable")]
#[cfg(test)]
mod test {
    use std::{sync::atomic::AtomicUsize, time::Duration};

    use zenoh_core::Wait;

    use crate::cancellation::CancellationToken;

    #[test]
    fn concurrent_cancel() {
        let ct = CancellationToken::default();

        let n = std::sync::Arc::new(AtomicUsize::new(0));
        let n_clone = n.clone();
        let f = move || {
            std::thread::sleep(Duration::from_secs(5));
            n_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        };
        let _ = ct.add_on_cancel_handler(Box::new(f));

        let ct_clone = ct.clone();
        let n_clone = n.clone();
        let t = std::thread::spawn(move || {
            ct_clone.cancel().wait().unwrap();
            n_clone.load(std::sync::atomic::Ordering::SeqCst)
        });
        ct.cancel().wait().unwrap();
        assert_eq!(n.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(t.join().unwrap(), 1);
    }

    #[test]
    fn concurrent_cancel_with_err() {
        let ct = CancellationToken::default();

        let n = std::sync::Arc::new(AtomicUsize::new(0));
        let n_clone = n.clone();
        let f = move || {
            std::thread::sleep(Duration::from_secs(5));
            n_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            bail!("Error");
        };
        let _ = ct.add_on_cancel_handler(Box::new(f));

        let ct_clone = ct.clone();
        let n_clone = n.clone();
        let t = std::thread::spawn(move || {
            ct_clone.cancel().wait().unwrap_err();
            n_clone.load(std::sync::atomic::Ordering::SeqCst)
        });
        ct.cancel().wait().unwrap_err();
        assert_eq!(n.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(t.join().unwrap(), 1);
    }

    /// Upstream's handler registration (`zenoh/src/api/cancellation.rs` @
    /// `fn add_on_cancel_handler_inner`, line 245, and `fn remove_on_cancel_handler`, line 273):
    /// an id while the token is not cancelled, each id once, and the handler handed back once the
    /// cancel has taken the handlers; a handler removed by its id is not run, and its id is found
    /// once.
    #[test]
    fn a_handler_is_run_once_by_the_cancel_unless_removed_and_refused_after_it() {
        use std::sync::atomic::Ordering;

        let ct = CancellationToken::default();
        let runs = std::sync::Arc::new(AtomicUsize::new(0));
        let counting = |runs: &std::sync::Arc<AtomicUsize>| {
            let runs = runs.clone();
            move || {
                runs.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
        };
        let kept = ct
            .add_on_cancel_handler(counting(&runs))
            .unwrap_or_else(|_| panic!("a token not cancelled takes a handler"));
        let removed = ct
            .add_on_cancel_handler(counting(&runs))
            .unwrap_or_else(|_| panic!("a token not cancelled takes a handler"));
        assert_ne!(kept, removed, "each handler has an id of its own");
        assert!(ct.remove_on_cancel_handler(removed));
        assert!(!ct.remove_on_cancel_handler(removed), "an id is found once");
        assert!(!ct.is_cancelled());
        ct.cancel().wait().expect("cancels");
        assert!(ct.is_cancelled());
        assert_eq!(runs.load(Ordering::SeqCst), 1, "the kept handler ran once");
        assert!(
            ct.add_on_cancel_handler(counting(&runs)).is_err(),
            "a cancelled token hands the handler back"
        );
        assert!(
            !ct.remove_on_cancel_handler(kept),
            "nothing is left to remove"
        );
        ct.cancel()
            .wait()
            .expect("a second cancel answers as the first");
        assert_eq!(runs.load(Ordering::SeqCst), 1, "no handler runs twice");
    }

    /// Upstream's wait (`zenoh/src/api/cancellation.rs` @ `fn cancel_inner(&self)`, line 296,
    /// whose `Ok(_)` arm waits on the sync group, line 299): a cancel
    /// whose handlers succeeded returns only once every notifier taken before it was let go of,
    /// and the token gives no notifier after it. A query holds one until its callback is dropped,
    /// so this is what makes "the callback is called no more once cancel returns" hold.
    #[test]
    fn a_cancel_returns_once_every_notifier_taken_before_it_is_let_go_of() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let ct = CancellationToken::default();
        let notifier = ct
            .notifier()
            .expect("a token not cancelled gives a notifier");
        let let_go = std::sync::Arc::new(AtomicBool::new(false));
        let holder = {
            let let_go = let_go.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                let_go.store(true, Ordering::SeqCst);
                drop(notifier);
            })
        };
        ct.cancel().wait().expect("cancels");
        assert!(
            let_go.load(Ordering::SeqCst),
            "the cancel returned before the notifier was let go of"
        );
        holder.join().expect("the holder ends");
        assert!(
            ct.notifier().is_none(),
            "a cancelled token gives no notifier"
        );
    }

    /// Upstream's failed cancel (`zenoh/src/api/cancellation.rs` @ `fn cancel_inner(&self)`,
    /// line 296, whose `Err(_)` arm closes the sync group, line 300):
    /// a handler's error is the cancel's, which then waits for no notifier, and the token reads
    /// cancelled.
    #[test]
    fn a_failed_handler_fails_the_cancel_which_then_waits_for_no_notifier() {
        let ct = CancellationToken::default();
        let _held = ct
            .notifier()
            .expect("a token not cancelled gives a notifier");
        let _ = ct.add_on_cancel_handler(|| bail!("refused"));
        let error = ct.cancel().wait().expect_err("the handler's error");
        assert!(error.to_string().contains("refused"), "{error}");
        assert!(ct.is_cancelled());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_cancel_async() {
        let ct = CancellationToken::default();

        let n = std::sync::Arc::new(AtomicUsize::new(0));
        let n_clone = n.clone();
        let f = move || {
            std::thread::sleep(Duration::from_secs(5));
            n_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        };
        let _ = ct.add_on_cancel_handler(Box::new(f));

        let ct_clone = ct.clone();
        let n_clone = n.clone();
        let t = tokio::spawn(async move {
            ct_clone.cancel().await.unwrap();
            n_clone.load(std::sync::atomic::Ordering::SeqCst)
        });
        ct.cancel().await.unwrap();
        assert_eq!(n.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(t.await.unwrap(), 1);
    }
}

#[cfg(test)]
mod blocking_tests {
    use std::time::{Duration, Instant};

    use super::blocking;

    /// With one worker, a sleep of the runtime can only end while another task of the worker
    /// blocks if the worker gave its core to another thread when it began to.
    #[test]
    fn a_blocking_call_on_a_worker_leaves_the_timers_of_its_runtime_running() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("a runtime");
        let slept = runtime.block_on(async {
            let blocker = tokio::spawn(async {
                blocking(|| std::thread::sleep(Duration::from_millis(1500)));
            });
            let started = Instant::now();
            tokio::time::sleep(Duration::from_millis(100)).await;
            let slept = started.elapsed();
            blocker.await.expect("the blocking task ends");
            slept
        });
        assert!(
            slept < Duration::from_millis(1000),
            "the sleep ended after {slept:?}, when the blocking call had ended"
        );
    }

    /// On a thread of a single-threaded runtime, where `block_in_place` is refused, and on one of
    /// no runtime, the operation just runs.
    #[test]
    fn a_blocking_call_off_a_multi_threaded_runtime_just_runs() {
        assert_eq!(blocking(|| 1), 1);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        assert_eq!(runtime.block_on(async { blocking(|| 2) }), 2);
    }
}
