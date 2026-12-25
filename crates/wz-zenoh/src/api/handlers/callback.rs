//
// Copyright (c) 2023 ZettaScale Technology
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
// src/api/handlers/callback.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). It adds
// `Ordered`, the queue a callback is called from when the item comes from the thread of a face, and
// each call tells the watch of the receive runtime (`receive_watch`).

//! Callback handler trait.

use std::{fmt, sync::Arc};

use crate::api::handlers::IntoHandler;

/// A function that can transform an [`FnMut`]`(T)` into
/// an [`Fn`]`(T)` with the help of a [`Mutex`](std::sync::Mutex).
pub fn locked<T>(fnmut: impl FnMut(T)) -> impl Fn(T) {
    let lock = std::sync::Mutex::new(fnmut);
    move |x| zlock!(lock)(x)
}

pub trait CallbackParameter: 'static {
    type Message<'a>;

    fn from_message(msg: Self::Message<'_>) -> Self;
}

trait CallbackImpl<T>: Send + Sync {
    fn call(&self, t: T);

    fn call_with_message(&self, msg: T::Message<'_>)
    where
        T: CallbackParameter,
    {
        self.call(T::from_message(msg))
    }
}

impl<T, F: Fn(T) + Send + Sync> CallbackImpl<T> for F {
    fn call(&self, t: T) {
        self(t)
    }
}

struct Dropper<F>
where
    F: FnOnce() + Send + Sync,
{
    drop: Option<F>,
}
impl<F> Drop for Dropper<F>
where
    F: FnOnce() + Send + Sync,
{
    fn drop(&mut self) {
        if let Some(d) = self.drop.take() {
            (d)()
        }
    }
}
trait DropperTrait {}
impl<F> DropperTrait for Dropper<F> where F: FnOnce() + Send + Sync {}
/// Callback type used by zenoh entities.
///
/// This type stores the callback function passed to zenoh entities.
pub struct Callback<T> {
    callable: Arc<dyn CallbackImpl<T>>,
    drop: Option<Arc<dyn DropperTrait + Send + Sync>>,
}

impl<T> fmt::Debug for Callback<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Callback")
            .field("callable", &"..")
            .field("has_drop", &self.drop.is_some())
            .finish()
    }
}

impl<T> Clone for Callback<T> {
    fn clone(&self) -> Self {
        Self {
            callable: self.callable.clone(),
            drop: self.drop.clone(),
        }
    }
}

impl<T> Callback<T> {
    // upstream note: deprecate
    /// Instantiate a `Callback` from a callback function.
    pub fn new(cb: Arc<dyn Fn(T) + Send + Sync>) -> Self
    where
        T: 'static,
    {
        Self::from(move |msg| cb(msg))
    }

    /// Call the inner callback.
    #[inline]
    pub fn call(&self, arg: T) {
        #[cfg(all(unix, feature = "engine-coop", not(feature = "engine-tokio")))]
        crate::api::receive_watch::called();
        self.callable.call(arg)
    }

    pub(crate) fn call_with_message(&self, msg: T::Message<'_>)
    where
        T: CallbackParameter,
    {
        #[cfg(all(unix, feature = "engine-coop", not(feature = "engine-tokio")))]
        crate::api::receive_watch::called();
        self.callable.call_with_message(msg)
    }

    #[zenoh_macros::pub_visibility_if_internal]
    pub(crate) fn set_on_drop(&mut self, drop: impl FnOnce() + Send + Sync + 'static) {
        self.drop = Some(Arc::new(Dropper { drop: Some(drop) }));
    }
}

impl<T, F: Fn(T) + Send + Sync + 'static> From<F> for Callback<T> {
    fn from(value: F) -> Self {
        Self {
            callable: Arc::new(value),
            drop: None,
        }
    }
}

impl<T> IntoHandler<T> for Callback<T> {
    type Handler = ();
    fn into_handler(self) -> (Callback<T>, Self::Handler) {
        (self, ())
    }
}

impl<T, F, H> IntoHandler<T> for (F, H)
where
    F: Fn(T) + Send + Sync + 'static,
{
    type Handler = H;

    fn into_handler(self) -> (Callback<T>, Self::Handler) {
        (Callback::from(self.0), self.1)
    }
}

impl<T, H> IntoHandler<T> for (Callback<T>, H) {
    type Handler = H;

    fn into_handler(self) -> (Callback<T>, Self::Handler) {
        self
    }
}

impl<T: Send + 'static> IntoHandler<T> for (flume::Sender<T>, flume::Receiver<T>) {
    type Handler = flume::Receiver<T>;

    fn into_handler(self) -> (Callback<T>, Self::Handler) {
        let (sender, receiver) = self;
        (
            Callback::from(move |t| {
                if let Err(e) = sender.send(t) {
                    tracing::error!("{}", e)
                }
            }),
            receiver,
        )
    }
}

/// A handler containing two callback functions:
///  - `callback`: the typical callback function. `context` will be passed as its last argument.
///  - `drop`: a callback invoked when this handler is dropped.
///
/// It is guaranteed that:
///
///   - `callback` will never be called once `drop` has started.
///   - `drop` will only be called **once**, and **after** every `callback` has ended.
///   - The two previous guarantees imply that `call` and `drop` are never called concurrently.
pub struct CallbackDrop<Callback, DropFn>
where
    DropFn: FnMut() + Send + Sync + 'static,
{
    pub callback: Callback,
    pub drop: DropFn,
}

impl<Callback, DropFn> fmt::Debug for CallbackDrop<Callback, DropFn>
where
    DropFn: FnMut() + Send + Sync + 'static,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CallbackDrop")
            .field("callback", &"..")
            .field("drop", &"..")
            .finish()
    }
}

impl<Callback, DropFn> Drop for CallbackDrop<Callback, DropFn>
where
    DropFn: FnMut() + Send + Sync + 'static,
{
    fn drop(&mut self) {
        (self.drop)()
    }
}

impl<OnEvent, Event, DropFn> IntoHandler<Event> for CallbackDrop<OnEvent, DropFn>
where
    OnEvent: Fn(Event) + Send + Sync + 'static,
    DropFn: FnMut() + Send + Sync + 'static,
{
    type Handler = ();

    fn into_handler(self) -> (Callback<Event>, Self::Handler) {
        (move |evt| (self.callback)(evt), ()).into_handler()
    }
}

#[cfg(wz_engine)]
pub(crate) use ordered::Ordered;

#[cfg(all(
    feature = "engine-coop",
    not(feature = "engine-tokio"),
    feature = "program-driver"
))]
pub(crate) use blocking::InDriverTurn;
#[cfg(all(
    feature = "engine-coop",
    not(feature = "engine-tokio"),
    any(unix, feature = "program-driver")
))]
pub(crate) use blocking::InEngineTurn;
pub(crate) use blocking::{inside_a_callback, wait_for};

/// Where a wait that blocks may run.
///
/// Upstream refuses none: a callback that waits holds one worker of its receive runtime, and what
/// it waits for comes by a link another worker reads, or a get ends at its timeout on the network
/// runtime (`zenoh/src/api/session.rs` @
/// `tracing::debug!("Timeout on query {}! Send error and close.", qid);`). The cooperative engine
/// reads each face on an owner of its pool, a task of that receive runtime on a POSIX host, so a
/// wait inside an owner's callback is made the same way: the owner is marked for as long as it
/// waits, so its other faces are read by another, and its worker's place in the runtime is given
/// to another thread. A wait that would leave the sessions no owner to read, or no receive buffer
/// to read into, is refused with how many may wait, where upstream's callbacks would all wait until
/// their timeouts. One on the thread that reads the session's ports or makes its keep-alives'
/// turns, or on a driver of the program's, is refused as well: nothing else makes those turns
/// (D4 of `docs/zenoh-api-on-the-engine.md`). A build of another engine refuses none here.
mod blocking {
    use zenoh_result::ZResult;

    #[cfg(all(feature = "engine-coop", not(feature = "engine-tokio")))]
    std::thread_local! {
        /// How many callbacks of the engine the calling thread is inside.
        static DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Held while a callback of the engine runs on the calling thread, and let go of when it
    /// returns or unwinds.
    #[cfg(all(feature = "engine-coop", not(feature = "engine-tokio")))]
    pub(super) struct InCallback(());

    #[cfg(all(feature = "engine-coop", not(feature = "engine-tokio")))]
    impl InCallback {
        pub(super) fn enter() -> Self {
            DEPTH.with(|depth| depth.set(depth.get() + 1));
            Self(())
        }
    }

    #[cfg(all(feature = "engine-coop", not(feature = "engine-tokio")))]
    impl Drop for InCallback {
        fn drop(&mut self) {
            DEPTH.with(|depth| depth.set(depth.get() - 1));
        }
    }

    #[cfg(all(
        feature = "engine-coop",
        not(feature = "engine-tokio"),
        feature = "program-driver"
    ))]
    std::thread_local! {
        /// How many turns of a driver of the program's the calling thread is inside.
        static TURNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Held while a driver of the program's turns a session on the calling thread
    /// (`program-driver`), and let go of when the turn returns or unwinds: what the turn reads
    /// is handed to its callback there (`in_a_driver_turn`).
    #[cfg(all(
        feature = "engine-coop",
        not(feature = "engine-tokio"),
        feature = "program-driver"
    ))]
    pub(crate) struct InDriverTurn(());

    #[cfg(all(
        feature = "engine-coop",
        not(feature = "engine-tokio"),
        feature = "program-driver"
    ))]
    impl InDriverTurn {
        pub(crate) fn enter() -> Self {
            TURNS.with(|turns| turns.set(turns.get() + 1));
            Self(())
        }
    }

    #[cfg(all(
        feature = "engine-coop",
        not(feature = "engine-tokio"),
        feature = "program-driver"
    ))]
    impl Drop for InDriverTurn {
        fn drop(&mut self) {
            TURNS.with(|turns| turns.set(turns.get() - 1));
        }
    }

    /// Whether the calling thread is inside a turn of a driver of the program's.
    #[cfg(all(
        feature = "engine-coop",
        not(feature = "engine-tokio"),
        feature = "program-driver"
    ))]
    pub(super) fn in_a_driver_turn() -> bool {
        TURNS.with(std::cell::Cell::get) > 0
    }

    #[cfg(all(
        feature = "engine-coop",
        not(feature = "engine-tokio"),
        any(unix, feature = "program-driver")
    ))]
    std::thread_local! {
        /// How many turns of a session the calling thread is inside that no other thread makes:
        /// its reader's in its seat, its keep-alives', and both of a driver of the program's.
        static ENGINE_TURNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Held while the calling thread makes a turn of a session that no other thread makes, and let
    /// go of when the turn returns or unwinds: a callback in it may not wait (`wait_for`). An
    /// owner's turn is none of these.
    #[cfg(all(
        feature = "engine-coop",
        not(feature = "engine-tokio"),
        any(unix, feature = "program-driver")
    ))]
    pub(crate) struct InEngineTurn(());

    #[cfg(all(
        feature = "engine-coop",
        not(feature = "engine-tokio"),
        any(unix, feature = "program-driver")
    ))]
    impl InEngineTurn {
        pub(crate) fn enter() -> Self {
            ENGINE_TURNS.with(|turns| turns.set(turns.get() + 1));
            Self(())
        }
    }

    #[cfg(all(
        feature = "engine-coop",
        not(feature = "engine-tokio"),
        any(unix, feature = "program-driver")
    ))]
    impl Drop for InEngineTurn {
        fn drop(&mut self) {
            ENGINE_TURNS.with(|turns| turns.set(turns.get() - 1));
        }
    }

    /// Whether the calling thread, no owner of faces, makes a turn of a session no other makes. On
    /// Windows the engine makes the reader's and the keep-alives' on threads of its own, which
    /// nothing here tells from the program's: every such callback counts as in one.
    #[cfg(all(feature = "engine-coop", not(feature = "engine-tokio")))]
    fn in_an_engine_turn() -> bool {
        #[cfg(any(unix, feature = "program-driver"))]
        if ENGINE_TURNS.with(std::cell::Cell::get) > 0 {
            return true;
        }
        cfg!(not(unix))
    }

    /// Make `wait`, a wait that blocks named `what`, unless `arrived` answers with what is there
    /// already. Inside a callback of the cooperative engine the wait is made where another thread
    /// can bring what it waits for, and refused by name elsewhere; what has arrived is given
    /// wherever it is asked.
    #[cfg(all(feature = "engine-coop", not(feature = "engine-tokio")))]
    pub(crate) fn wait_for<R>(
        what: &str,
        arrived: impl FnOnce() -> Option<R>,
        wait: impl FnOnce() -> R,
    ) -> ZResult<R> {
        use wz_capi_coop::{mark_wait_in_callback, CallbackWait, CallbackWaitRefused};

        if DEPTH.with(std::cell::Cell::get) == 0 {
            return Ok(wait());
        }
        if let Some(arrived) = arrived() {
            return Ok(arrived);
        }
        match mark_wait_in_callback() {
            // The owner is a task of the receive runtime, whose worker this thread is: its place is
            // given to another thread, so as many workers read as before the wait. An owner that is a
            // thread of the pool's is on no runtime, where this makes the wait and nothing more.
            // Never on another thread: one inside a runtime of one thread, or a `LocalSet`, panics.
            CallbackWait::Marked(_marked) => Ok(tokio::task::block_in_place(wait)),
            CallbackWait::MarkedAlready => Ok(wait()),
            CallbackWait::NoOwner if !in_an_engine_turn() => Ok(wait()),
            CallbackWait::NoOwner => bail!(
                "{what} inside a callback of the cooperative engine would wait for the thread \
                 that runs the callback, which reads the session: take what has arrived with \
                 `try_recv` or `try_iter`, or wait on another thread"
            ),
            CallbackWait::Refused(CallbackWaitRefused::Owners { waits }) => bail!(
                "{what} inside a callback of the cooperative engine would leave no thread to read \
                 the sessions' links: {waits} of the process's callbacks may wait at once, and as \
                 many do; take what has arrived with `try_recv` or `try_iter`, or wait on another \
                 thread"
            ),
            CallbackWait::Refused(CallbackWaitRefused::ReceiveBuffers { waits }) => bail!(
                "{what} inside a callback of the cooperative engine would hold the last receive \
                 buffer the session's links share: {waits} of the session's callbacks may wait at \
                 once, and as many do; take what has arrived with `try_recv` or `try_iter`, or \
                 wait on another thread"
            ),
        }
    }

    /// Every wait may block in a build of another engine.
    #[cfg(not(all(feature = "engine-coop", not(feature = "engine-tokio"))))]
    pub(crate) fn wait_for<R>(
        _what: &str,
        _arrived: impl FnOnce() -> Option<R>,
        wait: impl FnOnce() -> R,
    ) -> ZResult<R> {
        Ok(wait())
    }

    /// Whether the calling thread is inside a callback of the cooperative engine, so a step that
    /// would hand work to another thread and wait for it must do the work here instead.
    #[cfg(all(feature = "engine-coop", not(feature = "engine-tokio")))]
    pub(crate) fn inside_a_callback() -> bool {
        DEPTH.with(std::cell::Cell::get) > 0
    }

    /// No thread of another engine's is one a callback must not wait for.
    #[cfg(not(all(feature = "engine-coop", not(feature = "engine-tokio"))))]
    pub(crate) fn inside_a_callback() -> bool {
        false
    }
}

#[cfg(wz_engine)]
mod ordered {
    //! Where the callback of an entity runs.
    //!
    //! Upstream runs a callback on a worker of its receive runtime, and a program writes for that:
    //! its callback may call `tokio::task::block_in_place` and wait for another thread, as
    //! upstream's own tests of the session do. The thread that reads a face here is not a worker
    //! (it drives a single-threaded runtime over state that is not `Send`), so a callback called
    //! on it would be refused `block_in_place`, and one that waits for the face would wait for the
    //! thread it is on.
    //!
    //! A callback is therefore run by a task of the receive runtime ([`ZRuntime::RX`]). What an
    //! entity is handed is queued in the order it came, and one task at a time drains the queue,
    //! so a callback is never called twice at once and sees its items in order, as it does on a
    //! thread of its own. A callback still running keeps no delivery waiting, and one that panics
    //! costs its own item alone. The queue holds what keeps a wait on the entity's group open (its
    //! notifier), so a wait that returns has seen the last callback return and drop what it held.

    use std::{
        collections::VecDeque,
        panic::{catch_unwind, AssertUnwindSafe},
        sync::Arc,
    };

    use wz_host_sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    };
    use zenoh_runtime::ZRuntime;

    use super::Callback;
    use crate::api::cancellation::SyncGroupNotifier;

    /// Whether the calling thread is inside a single-threaded runtime: where `block_in_place` is
    /// refused, and where a call that waits for the thread it runs on never returns.
    fn on_a_single_threaded_runtime() -> bool {
        tokio::runtime::Handle::try_current().is_ok_and(|handle| {
            handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::CurrentThread
        })
    }

    /// Whether a delivery made on the calling thread is called there, and not queued for a task
    /// of the receive runtime. A turn of a driver of the program's is: the program gave the
    /// session a task of its own runtime to be turned on, and a queue would start the receive
    /// runtime's threads beside it for a callback the turn can call itself.
    fn called_where_delivered() -> bool {
        #[cfg(all(
            feature = "engine-coop",
            not(feature = "engine-tokio"),
            feature = "program-driver"
        ))]
        if super::blocking::in_a_driver_turn() {
            return true;
        }
        !on_a_single_threaded_runtime()
    }

    /// A callback and the items waiting for it, in the order they were delivered.
    pub(crate) struct Ordered<T: Send + 'static> {
        callback: Callback<T>,
        /// Held for as long as the queue is: the callback can be called while it is.
        _notifier: Option<SyncGroupNotifier>,
        queue: Mutex<VecDeque<T>>,
        /// Whether a task is draining the queue.
        running: AtomicBool,
    }

    impl<T: Send + 'static> Ordered<T> {
        pub(crate) fn new(callback: Callback<T>, notifier: Option<SyncGroupNotifier>) -> Arc<Self> {
            Arc::new(Self {
                callback,
                _notifier: notifier,
                queue: Mutex::new(VecDeque::new()),
                running: AtomicBool::new(false),
            })
        }

        /// Hand `item` to the callback. Called from a thread that may block (one of a
        /// multi-threaded runtime, or none of a runtime's: the thread of a program that publishes
        /// to its own session), it is called there, as upstream calls the callback of a delivery
        /// a session makes to itself. Called from the thread of a face, which drives a
        /// single-threaded runtime, it is queued, and a task drains the queue unless one does.
        /// Called inside a turn of a driver of the program's, it is called there whatever the
        /// runtime (`called_where_delivered`).
        pub(crate) fn deliver(self: &Arc<Self>, item: T) {
            if called_where_delivered() {
                #[cfg(all(feature = "engine-coop", not(feature = "engine-tokio")))]
                let _inside = super::blocking::InCallback::enter();
                self.callback.call(item);
                return;
            }
            if self.queue(item) {
                let drain = Arc::clone(self);
                ZRuntime::RX.spawn(async move { drain.drain() });
            }
        }

        /// Queue `item`: whether its caller owes a [`Self::drain`], as nobody makes one.
        fn queue(&self, item: T) -> bool {
            self.queue.lock().push_back(item);
            !self.running.swap(true, Ordering::AcqRel)
        }

        /// The first item queued. A call of its own, so that the queue is let go of before the
        /// item is called: a guard taken in the head of a `while let` lives as long as its body.
        fn pop(&self) -> Option<T> {
            self.queue.lock().pop_front()
        }

        /// Call the callback with every item queued, in their order.
        fn drain(&self) {
            loop {
                while let Some(item) = self.pop() {
                    // A panic is the panic hook's to tell, as that of a task is: what is queued
                    // behind the item has no other call to come.
                    let _ = catch_unwind(AssertUnwindSafe(|| self.callback.call(item)));
                }
                self.running.store(false, Ordering::Release);
                // An item delivered after the last pop and before the flag fell found the flag set
                // and started nothing: it is taken here, unless a delivery has started a task for
                // it.
                if self.queue.lock().is_empty() || self.running.swap(true, Ordering::AcqRel) {
                    return;
                }
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use std::sync::{mpsc, OnceLock, Weak};

        use wz_host_sync::model;

        use super::*;

        /// A delivery made while the callback runs waits for nothing: the face goes on reading,
        /// which the callback may be waiting for. The model names the thread that waits for
        /// itself where the queue is held during the call.
        #[test]
        fn a_delivery_made_while_the_callback_runs_waits_for_nothing() {
            model::simulate(|| {
                let called = Arc::new(Mutex::new(Vec::new()));
                let entity = Arc::new(OnceLock::<Weak<Ordered<u32>>>::new());
                let (calls, delivers_to) = (called.clone(), entity.clone());
                let ordered = Ordered::new(
                    Callback::from(move |item: u32| {
                        calls.lock().push(item);
                        if item == 0 {
                            let entity = delivers_to.get().and_then(Weak::upgrade).unwrap();
                            assert!(!entity.queue(1), "the drain under way takes it");
                            calls.lock().push(item);
                        }
                    }),
                    None,
                );
                entity.set(Arc::downgrade(&ordered)).unwrap();
                assert!(ordered.queue(0));
                ordered.drain();
                assert_eq!(*called.lock(), [0, 0, 1]);
            });
        }

        /// A callback that panics costs its own item alone: what was queued behind it is called by
        /// the same drain, and the next delivery owes a drain again.
        #[test]
        fn a_callback_that_panics_keeps_no_item_behind_it() {
            let called = Arc::new(Mutex::new(Vec::new()));
            let calls = called.clone();
            let ordered = Ordered::new(
                Callback::from(move |item: u32| {
                    assert!(item != 0, "the first item is refused");
                    calls.lock().push(item);
                }),
                None,
            );
            assert!(ordered.queue(0));
            assert!(!ordered.queue(1));
            ordered.drain();
            assert_eq!(*called.lock(), [1]);
            assert!(ordered.queue(2));
            ordered.drain();
            assert_eq!(*called.lock(), [1, 2]);
        }

        #[test]
        fn a_delivery_from_a_thread_that_may_block_is_called_there() {
            let (sender, received) = mpsc::channel();
            let ordered = Ordered::new(
                Callback::from(move |_: u32| {
                    let _ = sender.send(std::thread::current().id());
                }),
                None,
            );
            ordered.deliver(1);
            assert_eq!(
                received.try_recv(),
                Ok(std::thread::current().id()),
                "the callback was called before `deliver` returned, on the caller's thread"
            );
        }

        /// The items a face delivers reach the callback once each, in their order and one call at
        /// a time, in every schedule of the face and the tasks that drain the queue. Turned red by
        /// a drain that ends without a look at what came as its flag fell, or by a delivery that
        /// starts one beside another.
        #[test]
        fn the_items_reach_the_callback_in_the_order_they_were_delivered() {
            model::check(|| {
                let called = Arc::new(Mutex::new(Vec::new()));
                let calls = called.clone();
                let ordered = Ordered::new(
                    Callback::from(move |item: u32| {
                        // Once as the call begins and once as it ends.
                        calls.lock().push(item);
                        calls.lock().push(item);
                    }),
                    None,
                );
                let drained = &ordered;
                model::scope(|tasks| {
                    for item in 0..3 {
                        if drained.queue(item) {
                            tasks.spawn(move || drained.drain());
                        }
                    }
                });
                assert_eq!(*called.lock(), [0, 0, 1, 1, 2, 2]);
            });
        }

        /// What a face delivers from the single-threaded runtime it drives is called by a task that
        /// may block in place, as upstream's tests do in a callback. The channel ends once the last
        /// drain let go of the entity, so an item nobody calls ends the test too.
        #[test]
        fn a_delivery_from_a_face_is_called_where_it_may_block() {
            let (sender, received) = mpsc::channel();
            let ordered = Ordered::new(
                Callback::from(move |item: u32| {
                    let may_block = catch_unwind(|| tokio::task::block_in_place(|| ())).is_ok();
                    let _ = sender.send((item, may_block));
                }),
                None,
            );
            tokio::runtime::Builder::new_current_thread()
                .build()
                .expect("a runtime")
                .block_on(async {
                    for item in 0..3 {
                        ordered.deliver(item);
                    }
                });
            drop(ordered);
            assert_eq!(
                received.iter().collect::<Vec<_>>(),
                [(0, true), (1, true), (2, true)]
            );
        }
    }
}
