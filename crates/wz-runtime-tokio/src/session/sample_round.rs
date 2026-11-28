// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The calls a dispatch owes the session's shared subscriber callbacks, made by the thread that
//! dispatched once it has let the session's locks go.
//!
//! A subscriber declared with a shared callback (`Fn + Send + Sync`) keeps it in its row as an
//! [`ArcCallback`]: the closure and the latch of its calls (`docs/c-abi-architecture.md`, P11).
//! The row's sink runs with the observer held, so it begins a call on the latch and owes it to
//! the dispatch's span on this thread ([`RoundScope`]); the span's end, after the dispatch has let
//! the observer go, hands each owed sample over in the order the dispatch matched it, as the
//! cooperative engine's round of deliveries does. A frame of plain `Put`s is one begun call and a
//! range of the frame a `Put`, kept in lists this thread keeps the room of: no job, no cell, no
//! ticket.
//!
//! What no span of this thread is open for (a loopback publish, a dispatch that opens none) is
//! staged on the session's deferred queue, one job a sample, and begun when a drainer runs it.
//! So is what a dispatch matches while the queue holds something staged before it: the queue's
//! jobs run in the order they were staged, and a sample owed to the span would be handed before
//! them.

use std::cell::RefCell;

use wz_session_core::deferred_fire::DeferredFireQueue;
use wz_session_core::link::{RxBytes, SessionRuntime};
use wz_session_core::reliability::Reliability;
use wz_session_core::row_callback::{ArcCallback, RowCallback, Shared};
use wz_session_core::sample::QosLevel;
use wz_session_core::sink::{FrameSink, PlainSample, SampleView};

/// A subscriber callback the session calls through a shared borrow, from any thread.
pub(super) type SharedSampleFn = Box<dyn Fn(&dyn SampleView) + Send + Sync + 'static>;

/// A shared callback as its row and its subscriber's handle hold it: the closure and the latch of
/// its calls.
pub(super) type SharedSampleCallback = ArcCallback<SharedSampleFn>;

/// A call begun on a shared callback's latch, ended when it is dropped, made or not: a span that
/// unwinds ends its calls unmade, so the latch never counts a call nobody will end.
struct Begun(core::mem::ManuallyDrop<<SharedSampleCallback as RowCallback>::Call>);

impl Begun {
    /// A call begun by `begin`, or `None` once its subscriber is undeclared.
    fn of(begin: Option<<SharedSampleCallback as RowCallback>::Call>) -> Option<Self> {
        begin.map(|call| Self(core::mem::ManuallyDrop::new(call)))
    }

    /// Hand `sample` to the callback, unless its subscriber was undeclared since the call was
    /// begun: the call is made after the lock that began it, and an undeclare made meanwhile says
    /// the program wants nothing more of it.
    fn hand(&self, sample: &dyn SampleView) {
        let shared: &Shared<SharedSampleFn> = &self.0;
        if !shared.retired() {
            (shared.callback())(sample);
        }
    }
}

impl Drop for Begun {
    fn drop(&mut self) {
        // SAFETY: the call is taken out once, here, and the field is not read after.
        let call = unsafe { core::mem::ManuallyDrop::take(&mut self.0) };
        // SAFETY: an `ArcCallback`'s call holds its closure and its latch itself
        // (`READS_ROW_IN_PLACE` is false), so ending it reads no row.
        unsafe { <SharedSampleCallback as RowCallback>::end(call) };
    }
}

/// A call a span owes.
enum Owed {
    /// The plain `Put`s of one frame to one callback: the frame they are ranges of, which is one
    /// run of bytes when `single_run`.
    Frame {
        call: Begun,
        frame: RxBytes,
        single_run: bool,
        reliability: Reliability,
    },
    /// One sample to one callback, kept in the owned form.
    Sample {
        call: Begun,
        sample: Box<crate::sample::Sample>,
    },
}

/// One hand-over of a span, in the order the dispatch matched it.
#[derive(Clone, Copy)]
enum Step {
    /// A plain `Put` of the frame of owed call `owed`: its key's entry and its payload's range.
    Plain {
        owed: u32,
        key: u32,
        range: (u32, u32),
        qos: Option<QosLevel>,
    },
    /// The sample of owed call `owed`.
    Whole { owed: u32 },
}

/// What a span owes, out of the thread's round while it is made.
#[derive(Default)]
struct Owing {
    owed: Vec<Owed>,
    steps: Vec<Step>,
    /// The distinct keys of the span's plain `Put`s, in order of first appearance, then the room
    /// of earlier spans' keys.
    keys: Vec<String>,
    /// How many of `keys` are this span's.
    keys_held: usize,
}

impl Owing {
    const fn new() -> Self {
        Self {
            owed: Vec::new(),
            steps: Vec::new(),
            keys: Vec::new(),
            keys_held: 0,
        }
    }

    /// The entry of `sample`'s key among the span's keys, made in the room of an earlier span's
    /// key when there is one.
    fn key_entry(&mut self, sample: &PlainSample<'_>) -> u32 {
        // A sample that names the key of the one offered before it was offered to the same rows,
        // whose last step names that key.
        if sample.repeats_previous_key() {
            if let Some(Step::Plain { key, .. }) = self.steps.last() {
                return *key;
            }
        }
        let key = sample.keyexpr();
        let held = self.keys.get(..self.keys_held).unwrap_or_default();
        if let Some(index) = held.iter().rposition(|known| known == key) {
            return index as u32;
        }
        let index = self.keys_held;
        match self.keys.get_mut(index) {
            Some(room) => {
                room.clear();
                room.push_str(key);
            }
            None => self.keys.push(String::from(key)),
        }
        self.keys_held += 1;
        index as u32
    }

    /// Owe `sample` as a plain `Put` of the frame of owed call `owed`.
    fn push_plain(&mut self, owed: u32, sample: &PlainSample<'_>) {
        let key = self.key_entry(sample);
        let range = sample.payload_range();
        self.steps.push(Step::Plain {
            owed,
            key,
            range: (range.start as u32, range.end as u32),
            qos: sample.qos(),
        });
    }

    /// Hand every owed sample over, in order. A key is said to repeat only when the step before
    /// handed the same callback the same key.
    fn make(&self) {
        let mut previous = None;
        for step in &self.steps {
            match *step {
                Step::Plain {
                    owed,
                    key,
                    range,
                    qos,
                } => {
                    let (
                        Some(Owed::Frame {
                            call,
                            frame,
                            single_run,
                            reliability,
                        }),
                        Some(text),
                    ) = (self.owed.get(owed as usize), self.keys.get(key as usize))
                    else {
                        continue;
                    };
                    let mut sample = PlainSample::new(text, frame, range, *reliability, qos);
                    if previous == Some((owed, key)) {
                        sample = sample.with_unchanged_key();
                    }
                    if *single_run {
                        sample = sample.with_single_run_frame();
                    }
                    previous = Some((owed, key));
                    call.hand(&sample);
                }
                Step::Whole { owed } => {
                    previous = None;
                    if let Some(Owed::Sample { call, sample }) = self.owed.get(owed as usize) {
                        call.hand(&**sample);
                    }
                }
            }
        }
    }

    /// End every call and forget every step, keeping the lists' room.
    fn clear(&mut self) {
        self.owed.clear();
        self.steps.clear();
        self.keys_held = 0;
    }
}

/// This thread's round: the span a dispatch of it has open, and what the span owes.
struct Round {
    /// The number of the span open on this thread, `None` when none is.
    open: Option<u64>,
    owing: Owing,
}

impl Round {
    const fn new() -> Self {
        Self {
            open: None,
            owing: Owing::new(),
        }
    }
}

/// The number of the next span opened on any thread: a row's route names the span it was owed
/// to, and a number no other span of any thread has is one no other span takes for its own.
static NEXT_SPAN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

thread_local! {
    static ROUND: RefCell<Round> = const { RefCell::new(Round::new()) };
}

/// A dispatch's span on this thread: what the session's shared callbacks are owed while it is
/// open is handed over when it ends. Declared before the locks the dispatch takes, so it ends
/// after they are let go. A dispatch begun inside an open span joins it.
#[must_use = "what the span owes is handed over when it is dropped"]
pub(super) struct RoundScope {
    /// Whether this scope opened the span, and so makes what it owes.
    outermost: bool,
}

impl RoundScope {
    /// Open the span on this thread, or join the one that is open.
    pub(super) fn enter() -> Self {
        ROUND.with(|round| {
            let mut round = round.borrow_mut();
            if round.open.is_some() {
                return Self { outermost: false };
            }
            round.open = Some(NEXT_SPAN.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            Self { outermost: true }
        })
    }
}

impl Drop for RoundScope {
    fn drop(&mut self) {
        if !self.outermost {
            return;
        }
        // The span closes before what it owes is handed over, so a callback that dispatches opens
        // a span of its own, and its lists are taken out of the round so that span has its own.
        let owing = ROUND.with(|round| {
            let mut round = round.borrow_mut();
            round.open = None;
            if round.owing.owed.is_empty() {
                round.owing.clear();
                return None;
            }
            Some(core::mem::take(&mut round.owing))
        });
        let Some(mut owing) = owing else {
            return;
        };
        // A dispatch that unwinds hands nothing over; dropping what it owes ends its calls.
        if !std::thread::panicking() {
            owing.make();
        }
        owing.clear();
        ROUND.with(|round| {
            let mut round = round.borrow_mut();
            // A span opened by a callback left its own room; the room of the larger lists stays.
            if round.owing.steps.capacity() < owing.steps.capacity() {
                round.owing = owing;
            }
        });
    }
}

/// How a row delivers the plain `Put`s of the frame the dispatch is offering it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameRoute {
    /// No frame is being offered.
    Idle,
    /// Owed to span `span` of this thread, as its owed call `owed`.
    Owed { span: u64, owed: u32 },
    /// Staged on the queue, one job a `Put`.
    Staged,
    /// The subscriber was undeclared: nothing of the frame is handed.
    Dropped,
}

/// The sink a shared callback's row keeps in the subscriber table: what it is offered under the
/// observer's lock it owes to the dispatch's span on this thread, or stages on the queue.
pub(super) struct SharedSampleSink<R: SessionRuntime> {
    callback: SharedSampleCallback,
    queue: DeferredFireQueue<R>,
    frame: FrameRoute,
}

impl<R: SessionRuntime> SharedSampleSink<R> {
    /// The sink of `callback`, staging on `queue` what it cannot owe.
    pub(super) fn new(callback: SharedSampleCallback, queue: DeferredFireQueue<R>) -> Self {
        Self {
            callback,
            queue,
            frame: FrameRoute::Idle,
        }
    }

    /// Stage `view` on the queue, as a call begun when a drainer runs it: one the subscriber's
    /// undeclare finds staged is not begun, and is no call the undeclare waits for. The job holds
    /// the callback weakly, so a subscriber undeclared lets its closure go with its row and its
    /// handle, and not when a drain reaches the job.
    fn stage(&self, view: &dyn SampleView) {
        let callback = self.callback.downgrade();
        let sample = crate::sample::Sample::from_view(view);
        self.queue.stage(Box::new(move || {
            if let Some(call) = Begun::of(callback.begin()) {
                call.hand(&sample);
            }
        }));
    }

    /// Route the frame of `sample`, the first of it this row is offered, and deliver `sample`.
    fn open_frame(&mut self, sample: &PlainSample<'_>) {
        // Owed only while nothing staged before it waits on the queue.
        if self.queue.is_empty() {
            if let Some(route) = owe_frame(&self.callback, sample) {
                self.frame = route;
                return;
            }
        }
        self.frame = FrameRoute::Staged;
        self.stage(sample);
    }
}

/// Owe `sample`, the first plain `Put` of a frame, to the span open on this thread, beginning a
/// call of `callback` for the frame: the frame's route, or `None` when no span is open.
fn owe_frame(callback: &SharedSampleCallback, sample: &PlainSample<'_>) -> Option<FrameRoute> {
    ROUND.with(|round| {
        let mut round = round.borrow_mut();
        let span = round.open?;
        let Some(call) = Begun::of(callback.begin()) else {
            return Some(FrameRoute::Dropped);
        };
        let owing = &mut round.owing;
        let owed = owing.owed.len() as u32;
        owing.owed.push(Owed::Frame {
            call,
            frame: sample.frame().clone(),
            single_run: sample.frame().single_run_len().is_some(),
            reliability: sample.reliability(),
        });
        owing.push_plain(owed, sample);
        Some(FrameRoute::Owed { span, owed })
    })
}

/// Owe `sample` as a plain `Put` of owed call `owed` of span `span`: `false` when that span is
/// not the one open on this thread.
fn owe_plain(span: u64, owed: u32, sample: &PlainSample<'_>) -> bool {
    ROUND.with(|round| {
        let mut round = round.borrow_mut();
        if round.open != Some(span) {
            return false;
        }
        round.owing.push_plain(owed, sample);
        true
    })
}

/// Owe `view` whole to `callback` in the span open on this thread, which must be `span` when
/// one is named: `false` when it cannot be owed there. A subscriber undeclared is owed nothing,
/// and that is `true`.
fn owe_sample(span: Option<u64>, callback: &SharedSampleCallback, view: &dyn SampleView) -> bool {
    ROUND.with(|round| {
        let mut round = round.borrow_mut();
        let Some(open) = round.open else {
            return false;
        };
        if span.is_some_and(|span| span != open) {
            return false;
        }
        let Some(call) = Begun::of(callback.begin()) else {
            return true;
        };
        let owing = &mut round.owing;
        let owed = owing.owed.len() as u32;
        owing.owed.push(Owed::Sample {
            call,
            sample: Box::new(crate::sample::Sample::from_view(view)),
        });
        owing.steps.push(Step::Whole { owed });
        true
    })
}

impl<R: SessionRuntime> FrameSink for SharedSampleSink<R> {
    fn sample(&mut self, view: &dyn SampleView) {
        let owed = match self.frame {
            FrameRoute::Dropped => return,
            FrameRoute::Staged => false,
            // Beside the frame it interrupts: owed after its earlier `Put`s.
            FrameRoute::Owed { span, .. } => owe_sample(Some(span), &self.callback, view),
            FrameRoute::Idle => self.queue.is_empty() && owe_sample(None, &self.callback, view),
        };
        if !owed {
            self.stage(view);
        }
    }

    fn plain(&mut self, sample: &PlainSample<'_>) {
        match self.frame {
            FrameRoute::Owed { span, owed } => {
                // A route of an earlier span, whose frame did not end, is not this frame's.
                if !owe_plain(span, owed, sample) {
                    self.open_frame(sample);
                }
            }
            FrameRoute::Staged => self.stage(sample),
            FrameRoute::Dropped => {}
            FrameRoute::Idle => self.open_frame(sample),
        }
    }

    fn plain_frame_end(&mut self) {
        // The frame's call is the span's to make: nothing is handed over here.
        self.frame = FrameRoute::Idle;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime_impl::TokioRuntime;
    use std::sync::{Arc, Mutex};
    use wz_runtime_core::Runtime as _;

    /// What a callback was handed, each its key, its payload and whether it was told the key
    /// repeats, in the order it was handed.
    type Log = Arc<Mutex<Vec<(String, Vec<u8>, bool)>>>;

    /// A shared callback that logs what it is handed into `log`.
    fn logging(log: &Log) -> SharedSampleCallback {
        let log = Arc::clone(log);
        let callback: SharedSampleFn = Box::new(move |view: &dyn SampleView| {
            log.lock().expect("the log").push((
                view.keyexpr().to_owned(),
                view.payload().to_vec(),
                view.keyexpr_unchanged(),
            ));
        });
        ArcCallback::new(callback)
    }

    /// A row's sink over `callback`, and the queue it stages on.
    fn sink(
        callback: &SharedSampleCallback,
    ) -> (
        SharedSampleSink<TokioRuntime>,
        DeferredFireQueue<TokioRuntime>,
    ) {
        let queue = DeferredFireQueue::<TokioRuntime>::new();
        (
            SharedSampleSink::new(callback.clone(), queue.clone()),
            queue,
        )
    }

    /// Run what `queue` holds, as a session's drain does.
    fn drain(queue: &DeferredFireQueue<TokioRuntime>) -> usize {
        queue.drain(&TokioRuntime::new_mutex(()))
    }

    /// The entries of `log`, as the tests write them.
    fn entries(log: &Log) -> Vec<(String, Vec<u8>, bool)> {
        log.lock().expect("the log").clone()
    }

    fn entry(key: &str, payload: &str, unchanged: bool) -> (String, Vec<u8>, bool) {
        (key.to_owned(), payload.as_bytes().to_vec(), unchanged)
    }

    /// Offer `sink` the plain `Put`s `puts` of `frame`, each its key, its range and whether it
    /// repeats the key before it, and end the frame.
    fn offer(
        sink: &mut SharedSampleSink<TokioRuntime>,
        frame: &RxBytes,
        puts: &[(&str, (u32, u32), bool)],
    ) {
        for &(key, range, repeats) in puts {
            let mut sample = PlainSample::new(key, frame, range, Reliability::default(), None);
            if repeats {
                sample = sample.repeating_the_previous_key();
            }
            sink.plain(&sample);
        }
        sink.plain_frame_end();
    }

    /// A frame offered in a span is owed to it and handed over when the span ends, in order, each
    /// `Put` told whether its key repeats the one before; nothing is staged on the queue and
    /// nothing is handed before the end. Red on a sink that stages the frame or calls the callback
    /// while it is offered.
    #[test]
    fn a_frame_offered_in_a_span_is_handed_over_when_the_span_ends() {
        let log = Log::default();
        let callback = logging(&log);
        let (mut sink, queue) = sink(&callback);
        let frame = RxBytes::from(b"abcdefgh".to_vec());
        let span = RoundScope::enter();
        offer(
            &mut sink,
            &frame,
            &[
                ("k/a", (0, 2), false),
                ("k/a", (2, 4), true),
                ("k/b", (4, 6), false),
                ("k/a", (6, 8), false),
            ],
        );
        assert!(entries(&log).is_empty(), "nothing is handed under the lock");
        assert!(queue.is_empty(), "and nothing is staged");
        drop(span);
        assert_eq!(
            entries(&log),
            vec![
                entry("k/a", "ab", false),
                entry("k/a", "cd", true),
                entry("k/b", "ef", false),
                entry("k/a", "gh", false),
            ]
        );
        assert!(callback.retire(), "every call the span began has ended");
    }

    /// A frame offered with no span open is staged on the queue, one job a `Put`, and handed
    /// when the queue is drained. Red on a sink that hands it while it is offered.
    #[test]
    fn a_frame_offered_with_no_span_open_is_staged_on_the_queue() {
        let log = Log::default();
        let callback = logging(&log);
        let (mut sink, queue) = sink(&callback);
        let frame = RxBytes::from(b"abcd".to_vec());
        offer(
            &mut sink,
            &frame,
            &[("k/a", (0, 2), false), ("k/a", (2, 4), true)],
        );
        assert!(entries(&log).is_empty());
        assert_eq!(queue.len(), 2);
        assert_eq!(drain(&queue), 2);
        assert_eq!(
            entries(&log),
            vec![entry("k/a", "ab", false), entry("k/a", "cd", false)]
        );
    }

    /// A staged sample of a subscriber undeclared before the drain is not handed, and its job
    /// began no call the undeclare would wait for. Red on a job that hands what it holds without
    /// beginning a call on the latch.
    #[test]
    fn a_staged_sample_of_an_undeclared_subscriber_is_not_handed() {
        let log = Log::default();
        let callback = logging(&log);
        let (mut sink, queue) = sink(&callback);
        let frame = RxBytes::from(b"ab".to_vec());
        offer(&mut sink, &frame, &[("k/a", (0, 2), false)]);
        assert!(callback.retire(), "a staged sample is no call running");
        assert_eq!(drain(&queue), 1);
        assert!(entries(&log).is_empty());
    }

    /// A staged sample holds its callback weakly: a subscriber whose row and handle are gone lets
    /// its closure go before a drain reaches the job, which then hands nothing. Red on a job that
    /// holds the callback itself.
    #[test]
    fn a_staged_sample_does_not_keep_its_callback_alive() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        /// Set when the closure that owns it is let go of.
        struct Flag(Arc<AtomicBool>);
        impl Drop for Flag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let dropped = Arc::new(AtomicBool::new(false));
        let flag = Flag(Arc::clone(&dropped));
        let heard = Arc::new(AtomicUsize::new(0));
        let heard_cb = Arc::clone(&heard);
        let callback: SharedSampleFn = Box::new(move |_view: &dyn SampleView| {
            assert!(!flag.0.load(Ordering::SeqCst));
            heard_cb.fetch_add(1, Ordering::SeqCst);
        });
        let callback = ArcCallback::new(callback);
        let (mut sink, queue) = sink(&callback);
        let frame = RxBytes::from(b"ab".to_vec());
        offer(&mut sink, &frame, &[("k/a", (0, 2), false)]);
        drop(sink);
        drop(callback);
        assert!(
            dropped.load(Ordering::SeqCst),
            "the closure went with its row and its handle"
        );
        assert_eq!(drain(&queue), 1);
        assert_eq!(heard.load(Ordering::SeqCst), 0);
    }

    /// A frame offered while the queue holds what was staged before it is staged behind it, so
    /// the queue's job is run first. Red on a sink that owes the frame to the span whatever the
    /// queue holds.
    #[test]
    fn a_frame_offered_behind_a_staged_job_is_staged_behind_it() {
        let log = Log::default();
        let callback = logging(&log);
        let (mut sink, queue) = sink(&callback);
        let first = Arc::clone(&log);
        queue.stage(Box::new(move || {
            first
                .lock()
                .expect("the log")
                .push(("job".to_owned(), Vec::new(), false));
        }));
        let frame = RxBytes::from(b"ab".to_vec());
        let span = RoundScope::enter();
        offer(&mut sink, &frame, &[("k/a", (0, 2), false)]);
        drop(span);
        assert!(entries(&log).is_empty(), "the span owed nothing");
        assert_eq!(drain(&queue), 2);
        assert_eq!(
            entries(&log),
            vec![entry("job", "", false), entry("k/a", "ab", false)]
        );
    }

    /// A subscriber undeclared after its frame was owed and before the span ends is handed
    /// nothing, and the call owed for it is ended. Red on a hand-over that does not read the
    /// retirement, or a span that does not end what it owes.
    #[test]
    fn a_subscriber_undeclared_before_the_span_ends_is_handed_nothing() {
        let log = Log::default();
        let callback = logging(&log);
        let (mut sink, _queue) = sink(&callback);
        let frame = RxBytes::from(b"ab".to_vec());
        let span = RoundScope::enter();
        offer(&mut sink, &frame, &[("k/a", (0, 2), false)]);
        assert!(!callback.retire(), "the owed call runs until the span ends");
        drop(span);
        assert!(entries(&log).is_empty());
        assert!(callback.drained(), "the span ended the call it owed");
    }

    /// A dispatch that unwinds hands nothing over and ends the calls its span owed. Red on a span
    /// that leaves its calls counted when it is dropped by a panic.
    #[test]
    fn a_span_that_unwinds_ends_its_calls_unmade() {
        let log = Log::default();
        let callback = logging(&log);
        let (sink, _queue) = sink(&callback);
        let sink = Mutex::new(sink);
        let frame = RxBytes::from(b"ab".to_vec());
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _span = RoundScope::enter();
            offer(
                &mut sink.lock().expect("the sink"),
                &frame,
                &[("k/a", (0, 2), false)],
            );
            panic!("the dispatch unwinds");
        }));
        assert!(unwound.is_err());
        assert!(entries(&log).is_empty(), "nothing is handed over");
        assert!(callback.retire(), "no call of the span is left running");
    }

    /// A span entered inside an open one joins it: what both owe is handed over once, when the
    /// outer one ends. Red on an inner scope that makes the outer one's calls.
    #[test]
    fn a_span_entered_inside_an_open_one_joins_it() {
        let log = Log::default();
        let callback = logging(&log);
        let (mut sink, _queue) = sink(&callback);
        let frame = RxBytes::from(b"abcd".to_vec());
        let outer = RoundScope::enter();
        offer(&mut sink, &frame, &[("k/a", (0, 2), false)]);
        let inner = RoundScope::enter();
        offer(&mut sink, &frame, &[("k/b", (2, 4), false)]);
        drop(inner);
        assert!(
            entries(&log).is_empty(),
            "the joined scope hands nothing over"
        );
        drop(outer);
        assert_eq!(
            entries(&log),
            vec![entry("k/a", "ab", false), entry("k/b", "cd", false)]
        );
    }

    /// A row whose frame did not end in an earlier span owes its next frame to the span open now,
    /// under a call of its own: the earlier span's entry is never reused. Red on a sink that
    /// trusts its route without the span's number.
    #[test]
    fn a_route_left_by_an_earlier_span_is_not_reused() {
        let log = Log::default();
        let callback = logging(&log);
        let (mut sink, _queue) = sink(&callback);
        let frame = RxBytes::from(b"abcd".to_vec());
        let first = RoundScope::enter();
        sink.plain(&PlainSample::new(
            "k/a",
            &frame,
            (0, 2),
            Reliability::default(),
            None,
        ));
        drop(first);
        let second = RoundScope::enter();
        offer(&mut sink, &frame, &[("k/b", (2, 4), false)]);
        drop(second);
        assert_eq!(
            entries(&log),
            vec![entry("k/a", "ab", false), entry("k/b", "cd", false)]
        );
    }

    /// A whole sample offered in a span is owed beside the frame's `Put`s, in the order offered.
    /// Red on a sink that stages a whole sample while its frame is owed.
    #[test]
    fn a_whole_sample_is_owed_in_its_place_among_a_frames_puts() {
        let log = Log::default();
        let callback = logging(&log);
        let (mut sink, queue) = sink(&callback);
        let frame = RxBytes::from(b"abcd".to_vec());
        let span = RoundScope::enter();
        sink.plain(&PlainSample::new(
            "k/a",
            &frame,
            (0, 2),
            Reliability::default(),
            None,
        ));
        sink.sample(&wz_session_core::sink::BorrowedSample {
            keyexpr: "k/w",
            payload: b"whole",
            kind: wz_session_core::sample_kind::SampleKind::Put,
            reliability: Reliability::default(),
        });
        sink.plain(&PlainSample::new(
            "k/a",
            &frame,
            (2, 4),
            Reliability::default(),
            None,
        ));
        sink.plain_frame_end();
        drop(span);
        assert!(queue.is_empty());
        assert_eq!(
            entries(&log),
            vec![
                entry("k/a", "ab", false),
                entry("k/w", "whole", false),
                entry("k/a", "cd", false),
            ]
        );
    }
}
