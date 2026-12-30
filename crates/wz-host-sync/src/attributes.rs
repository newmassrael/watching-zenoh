// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The attributes of a thread the library starts, as a program states them: the bytes of its
//! stack, the CPUs it may run on and its priority under one of the host's scheduling policies
//! ([`ThreadAttributes`]), each its maker's or the host's default where it is not stated.
//!
//! A thread a spawn with them starts ([`spawn_attributed`]) is made with its stack, sets the rest
//! on itself before its body runs and tells the spawn whether the host took them: its body runs
//! only where the host took every attribute stated, and an attribute the host has no form of, or
//! does not take, is a refusal the spawn answers ([`AttributeRefused`]), never one left unset. What
//! can be judged before a thread is made is judged first ([`ThreadAttributes::check`]), so a
//! program that states one learns it when it states it.
//!
//! What each host takes:
//! - a stack: any size `pthread_attr_setstacksize` takes on a POSIX host, which refuses one below
//!   the host's least; any size on Windows, which rounds it up to its granularity;
//! - CPUs: on Linux and Android those the calling thread may run on (`sched_setaffinity`, read back
//!   once set, since the system drops a CPU it does not have without a word); on Windows those of
//!   the process's mask (`SetThreadAffinityMask`); on another host none;
//! - a priority: POSIX's `SCHED_FIFO` and `SCHED_RR` between the host's least and most level on a
//!   POSIX host; the time-sharing scheduler's own scale on Linux and Android (the thread's nice
//!   value) and on Windows (`SetThreadPriority`'s levels), its first-in-first-out and round-robin
//!   policies none;
//! - a name ([`ThreadName`]): given by the system's own call where it has one that names the
//!   calling thread (`PR_SET_NAME` on Linux and Android, `pthread_setname_np` on Apple's hosts,
//!   `SetThreadDescription` on Windows), and left out, never refused, where it has none, as a
//!   name only labels a thread for a person reading the system.
//!
//! An image's build (neither POSIX nor Windows) takes none: its kernel's call that starts a thread
//! is the image's, so a stated attribute is refused as one the host has no form of, a name left
//! out as above.

#[cfg(any(unix, windows))]
use core::alloc::Layout;
#[cfg(any(unix, windows))]
use core::ptr::NonNull;
#[cfg(any(unix, windows))]
use core::sync::atomic::Ordering;

#[cfg(any(unix, windows))]
use crate::word::AtomicU32;
#[cfg(any(unix, windows))]
use crate::{sys, Thread, ThreadRole};

/// A scheduling policy a thread's priority is stated under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchedulingPolicy {
    /// The host's time-sharing scheduler, the level on its own scale: the thread's nice value on
    /// Linux and Android (-20 the highest, 19 the lowest), a level `SetThreadPriority` takes on
    /// Windows (-15, -2 to 2, 15).
    System,
    /// First in, first out at a fixed level (POSIX's `SCHED_FIFO`), between the host's least and
    /// most level for it.
    Fifo,
    /// Round robin at a fixed level (POSIX's `SCHED_RR`), between the host's least and most level
    /// for it.
    RoundRobin,
}

/// A thread's priority: a level under a policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThreadPriority {
    /// The scheduler the level is of.
    pub policy: SchedulingPolicy,
    /// The level, on the policy's scale.
    pub level: i32,
}

/// The bytes a [`ThreadName`] is kept in, its NUL included: the room Linux keeps a thread's name
/// in (`TASK_COMM_LEN`) and the one FreeRTOS keeps a task's in by default
/// (`configMAX_TASK_NAME_LEN`), so a name the library takes is the whole name each host shows.
pub const THREAD_NAME_BYTES: usize = 16;

/// A thread's name, copied into the attributes and NUL-ended: at most `THREAD_NAME_BYTES - 1`
/// bytes of printable ASCII, empty for none. zenoh-pico's task attributes on a FreeRTOS platform
/// borrow the program's text (`z_task_attr_t`'s `name`, a `const char *`) and hand it to the
/// kernel, which copies at most `configMAX_TASK_NAME_LEN` bytes of it as the task is made; a name
/// kept here outlives the program's text and is never cut by a host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThreadName([u8; THREAD_NAME_BYTES]);

impl ThreadName {
    /// No name: the thread keeps the one its maker gives it.
    pub const NONE: Self = Self([0; THREAD_NAME_BYTES]);

    /// The name `text`, copied, or [`AttributeRefused::OutOfRange`] for one longer than
    /// `THREAD_NAME_BYTES - 1` bytes or holding a byte that is not printable ASCII, which a host
    /// would cut or show otherwise (Windows reads a description as UTF-16). Empty is [`Self::NONE`].
    pub const fn new(text: &[u8]) -> Result<Self, AttributeRefused> {
        if text.len() >= THREAD_NAME_BYTES {
            return Err(AttributeRefused::OutOfRange);
        }
        let mut name = [0u8; THREAD_NAME_BYTES];
        let mut at = 0;
        while at < text.len() {
            let byte = text[at];
            if !(byte.is_ascii_graphic() || byte == b' ') {
                return Err(AttributeRefused::OutOfRange);
            }
            name[at] = byte;
            at += 1;
        }
        Ok(Self(name))
    }

    /// Whether a name is stated.
    pub const fn is_stated(&self) -> bool {
        self.0[0] != 0
    }

    /// The name's bytes, its NUL left out.
    pub fn as_bytes(&self) -> &[u8] {
        let end = self
            .0
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(THREAD_NAME_BYTES);
        &self.0[..end]
    }

    /// Give the calling thread the name, where one is stated and the host has a call for it.
    #[cfg(any(unix, windows))]
    fn give_here(&self) {
        if self.is_stated() {
            crate::host::name_this_thread(&self.0);
        }
    }
}

/// What a program states of a thread the library starts; what it leaves zero, or `None`, is the
/// host's default or its maker's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThreadAttributes {
    /// The bytes of the thread's stack, 0 for the host's default.
    pub stack_bytes: usize,
    /// The CPUs the thread may run on, bit `n` CPU `n`, 0 for those its maker may run on.
    pub affinity: u64,
    /// The thread's priority, `None` for its maker's.
    pub priority: Option<ThreadPriority>,
    /// The thread's name, [`ThreadName::NONE`] for the one its maker gives it.
    pub name: ThreadName,
}

/// Why a thread with attributes was not started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttributeRefused {
    /// The host has no form of an attribute stated.
    Unsupported,
    /// A value the host does not take: a stack below its least, a CPU the thread may not run on,
    /// a level outside the policy's.
    OutOfRange,
    /// The host refused an attribute to this process (a real-time policy, a higher priority than
    /// its maker's, without the privilege for it).
    NotPermitted,
    /// The heap has no room for the thread's record.
    NoRoom,
    /// The system gave no thread.
    NoThread,
    /// The thread did not begin by the deadline its start stated: it runs nothing, its body
    /// dropped when it begins.
    #[cfg(feature = "thread-deadlines")]
    TimedOut,
}

impl From<crate::ThreadRefused> for AttributeRefused {
    fn from(refused: crate::ThreadRefused) -> Self {
        match refused {
            crate::ThreadRefused::NoRoom => Self::NoRoom,
            crate::ThreadRefused::NoThread => Self::NoThread,
        }
    }
}

impl ThreadAttributes {
    /// Nothing stated: every attribute the host's default or the maker's.
    pub const HOST: Self = Self {
        stack_bytes: 0,
        affinity: 0,
        priority: None,
        name: ThreadName::NONE,
    };

    /// Whether nothing is stated.
    pub const fn is_host(&self) -> bool {
        self.stack_bytes == 0
            && self.affinity == 0
            && self.priority.is_none()
            && !self.name.is_stated()
    }

    /// These attributes with no name: what a host that cannot name a thread takes of them.
    pub const fn unnamed(self) -> Self {
        Self {
            name: ThreadName::NONE,
            ..self
        }
    }

    /// Whether the thread sets an attribute on itself: its CPUs or its priority, which a host sets
    /// on a running thread, where a stack is the thread's from its making.
    #[cfg(any(unix, windows))]
    const fn set_on_thread(&self) -> bool {
        self.affinity != 0 || self.priority.is_some()
    }

    /// Whether the host takes every attribute stated, as far as it can be told before a thread is
    /// made: the refusal of the first it does not. A host may still refuse one as the thread sets
    /// it (`NotPermitted`, a CPU taken away since), which the spawn answers. A name is never
    /// refused: one [`ThreadName::new`] took is one every host shows whole or leaves out.
    pub fn check(&self) -> Result<(), AttributeRefused> {
        if self.stack_bytes != 0 {
            on_host::check_stack(self.stack_bytes)?;
        }
        if self.affinity != 0 {
            on_host::check_affinity(self.affinity)?;
        }
        if let Some(priority) = self.priority {
            on_host::check_priority(priority)?;
        }
        Ok(())
    }

    /// Set the CPUs and the priority stated on the calling thread.
    #[cfg(any(unix, windows))]
    fn apply_here(&self) -> Result<(), AttributeRefused> {
        if self.affinity != 0 {
            on_host::set_affinity_here(self.affinity)?;
        }
        if let Some(priority) = self.priority {
            on_host::set_priority_here(priority)?;
        }
        Ok(())
    }
}

/// [`Told::word`]: the thread has not set its attributes yet.
#[cfg(any(unix, windows))]
const PENDING: u32 = 0;
/// [`Told::word`]: the host took every attribute, and the body runs.
#[cfg(any(unix, windows))]
const TAKEN: u32 = 1;
/// [`Told::word`]: the spawn gave up at its deadline before the thread told it anything, and the
/// thread runs nothing.
#[cfg(all(any(unix, windows), feature = "thread-deadlines"))]
const WITHDRAWN: u32 = 2;
/// [`Told::word`]: past it, the refusal the host answered, by its place in [`REFUSALS`].
#[cfg(any(unix, windows))]
const REFUSED: u32 = 0x100;
/// The refusals a thread tells, by their place.
#[cfg(any(unix, windows))]
const REFUSALS: [AttributeRefused; 4] = [
    AttributeRefused::Unsupported,
    AttributeRefused::OutOfRange,
    AttributeRefused::NotPermitted,
    AttributeRefused::NoThread,
];

/// What a thread with attributes and its spawn share: the attributes it sets on itself, and the
/// word it tells the spawn by whether the host took them, which the spawn waits on. It lies in one
/// block of the heap with the thread's body ([`Carried`]), given back by the last of the two that
/// lets go of it.
#[cfg(any(unix, windows))]
struct Told {
    word: AtomicU32,
    /// Of the spawn and the thread, those that hold the block.
    holders: core::sync::atomic::AtomicU32,
    attributes: ThreadAttributes,
    /// End the body beside this, run first where asked to: the one thing that knows its type.
    end: unsafe fn(NonNull<Told>, bool),
    /// The block's, whose last holder knows the body's type no more.
    layout: Layout,
}

/// The block a start with attributes takes: what is told, first in it, and the thread's body.
#[cfg(any(unix, windows))]
#[repr(C)]
struct Carried<F> {
    told: Told,
    body: F,
}

#[cfg(any(unix, windows))]
impl Told {
    /// Tell the spawn what the host answered: whether the body runs, which with `thread-deadlines`
    /// it does not where the spawn gave up first.
    fn tell(&self, applied: Result<(), AttributeRefused>) -> bool {
        let word = match applied {
            Ok(()) => TAKEN,
            Err(refused) => REFUSALS
                .iter()
                .position(|&known| known == refused)
                .map_or(REFUSED, |at| REFUSED + at as u32),
        };
        #[cfg(not(feature = "thread-deadlines"))]
        self.word.swap(word, Ordering::Release);
        #[cfg(feature = "thread-deadlines")]
        if self
            .word
            .compare_exchange(PENDING, word, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return false;
        }
        sys::wake_all(&self.word);
        applied.is_ok()
    }

    /// Wait until the thread told what the host answered, or with `thread-deadlines` until the
    /// monotonic clock reads `deadline_ns`, where the spawn gives up: the word withdrawn first, so
    /// a thread that tells after it runs nothing.
    fn answer(
        &self,
        #[cfg(feature = "thread-deadlines")] deadline_ns: Option<u64>,
    ) -> Result<(), AttributeRefused> {
        loop {
            match self.word.load(Ordering::Acquire) {
                #[cfg(not(feature = "thread-deadlines"))]
                PENDING => sys::wait(&self.word, PENDING, None),
                #[cfg(feature = "thread-deadlines")]
                PENDING => match deadline_ns {
                    Some(deadline) if crate::monotonic_ns() >= deadline => {
                        if self
                            .word
                            .compare_exchange(
                                PENDING,
                                WITHDRAWN,
                                Ordering::AcqRel,
                                Ordering::Acquire,
                            )
                            .is_ok()
                        {
                            return Err(AttributeRefused::TimedOut);
                        }
                    }
                    _ => sys::wait(&self.word, PENDING, deadline_ns),
                },
                TAKEN => return Ok(()),
                #[cfg(feature = "thread-deadlines")]
                WITHDRAWN => return Err(AttributeRefused::TimedOut),
                refused => {
                    let at = refused.saturating_sub(REFUSED) as usize;
                    return Err(REFUSALS
                        .get(at)
                        .copied()
                        .unwrap_or(AttributeRefused::Unsupported));
                }
            }
        }
    }
}

/// Run `body` on a thread of the system with `attributes`, named by their name where one is stated,
/// and otherwise by `role` where one is given and `thread-names` is on: the thread, once it set the attributes stated on itself, or the refusal of
/// the first the host did not take, the body then dropped unrun and the thread joined. Nothing
/// stated is [`crate::spawn_fn`]'s thread; a stack alone is set as the thread is made, with no wait
/// for it. The stack stated is the body's own, beside what the host's C library takes of one for the
/// program's thread-locals.
#[cfg(any(unix, windows))]
pub fn spawn_attributed<F: FnOnce() + Send + 'static>(
    role: Option<&'static ThreadRole>,
    attributes: &ThreadAttributes,
    body: F,
) -> Result<Thread, AttributeRefused> {
    #[cfg(not(feature = "thread-deadlines"))]
    {
        spawn_told(role, attributes, body)
    }
    #[cfg(feature = "thread-deadlines")]
    {
        spawn_told(role, attributes, None, body)
    }
}

/// [`spawn_attributed`] whose spawn waits for the thread to begin until the monotonic clock reads
/// `start_by` ([`crate::monotonic_ns`]) at most: past it [`AttributeRefused::TimedOut`], the
/// thread left to end on its own, running nothing.
#[cfg(all(any(unix, windows), feature = "thread-deadlines"))]
pub fn spawn_attributed_by<F: FnOnce() + Send + 'static>(
    role: Option<&'static ThreadRole>,
    attributes: &ThreadAttributes,
    start_by: u64,
    body: F,
) -> Result<Thread, AttributeRefused> {
    spawn_told(role, attributes, Some(start_by), body)
}

/// One of the two holds of a [`Carried`] block, given back with the last.
#[cfg(any(unix, windows))]
struct Hold(NonNull<Told>);

#[cfg(any(unix, windows))]
impl core::ops::Deref for Hold {
    type Target = Told;

    fn deref(&self) -> &Told {
        // SAFETY: the block stands while this holds it, and what is told is reached shared alone.
        unsafe { self.0.as_ref() }
    }
}

#[cfg(any(unix, windows))]
impl Drop for Hold {
    fn drop(&mut self) {
        if self.holders.fetch_sub(1, Ordering::AcqRel) == 1 {
            let layout = self.layout;
            // SAFETY: the last hold is gone, so nothing reaches the block, whose body was ended by
            // the thread's part before its hold went; it was reserved with this layout.
            unsafe {
                self.0.drop_in_place();
                alloc::alloc::dealloc(self.0.as_ptr().cast::<u8>(), layout);
            }
        }
    }
}

/// The thread's part of a [`Carried`] block: its hold, and the body, run once or let go of unrun.
#[cfg(any(unix, windows))]
struct OnThread(NonNull<Told>);

// SAFETY: made of a `Send` body alone (`carry`), which it owns; what is told is atomic, or written
// before the thread is made and only read after.
#[cfg(any(unix, windows))]
unsafe impl Send for OnThread {}

#[cfg(any(unix, windows))]
impl OnThread {
    fn told(&self) -> &Told {
        // SAFETY: the block stands while this holds it, and what is told is reached shared alone.
        unsafe { self.0.as_ref() }
    }

    /// Run the body.
    fn run(self) {
        let part = core::mem::ManuallyDrop::new(self);
        let end = part.told().end;
        // SAFETY: `end` was made with the block for the body in it, and nothing ends it again: the
        // value it was held by is not dropped.
        unsafe { end(part.0, true) }
    }
}

#[cfg(any(unix, windows))]
impl Drop for OnThread {
    fn drop(&mut self) {
        let end = self.told().end;
        // SAFETY: as in `run`, which drops no value it ran.
        unsafe { end(self.0, false) }
    }
}

/// `attributes` and `body` in one block of the heap, held by the spawn and by the thread to be;
/// [`AttributeRefused::NoRoom`], the body dropped, where the heap has no room for it. One block, so
/// the thread's record holds a word of it whatever the body's size, and a start is refused at one
/// place.
#[cfg(any(unix, windows))]
fn carry<F: FnOnce() + Send + 'static>(
    attributes: &ThreadAttributes,
    body: F,
) -> Result<(Hold, OnThread), AttributeRefused> {
    /// # Safety
    /// `at` is a [`Carried`] block of a body `F`, ended once, by the thread's part, whose hold
    /// goes with it.
    unsafe fn end<F: FnOnce()>(at: NonNull<Told>, run: bool) {
        // SAFETY: the caller's contract: the body lies in the block and is taken out of it once.
        let body = unsafe { (&raw const (*at.cast::<Carried<F>>().as_ptr()).body).read() };
        // The block goes before the body runs, which may be as long as the thread lives.
        drop(Hold(at));
        if run {
            body();
        }
    }
    let layout = Layout::new::<Carried<F>>();
    // SAFETY: a block that holds what is told has a size.
    let block = unsafe { alloc::alloc::alloc(layout) }.cast::<Carried<F>>();
    let block = NonNull::new(block).ok_or(AttributeRefused::NoRoom)?;
    // SAFETY: the block is this call's alone, sized and aligned for what is written.
    unsafe {
        block.write(Carried {
            told: Told {
                word: AtomicU32::new(PENDING),
                holders: core::sync::atomic::AtomicU32::new(2),
                attributes: *attributes,
                end: end::<F>,
                layout,
            },
            body,
        });
    }
    // SAFETY: a place in the block, whose first bytes it is.
    let told = unsafe { NonNull::new_unchecked(&raw mut (*block.as_ptr()).told) };
    Ok((Hold(told), OnThread(told)))
}

/// [`spawn_attributed`], with a deadline of the start in a build with `thread-deadlines`.
#[cfg(any(unix, windows))]
fn spawn_told<F: FnOnce() + Send + 'static>(
    role: Option<&'static ThreadRole>,
    attributes: &ThreadAttributes,
    #[cfg(feature = "thread-deadlines")] start_by: Option<u64>,
    body: F,
) -> Result<Thread, AttributeRefused> {
    attributes.check()?;
    // A stated name is the thread's whole name, so the role does not number one of its own too.
    let role = if attributes.name.is_stated() {
        None
    } else {
        role
    };
    let name = attributes.name;
    let body = move || {
        name.give_here();
        body();
    };
    #[cfg(not(feature = "thread-deadlines"))]
    let waits = attributes.set_on_thread();
    #[cfg(feature = "thread-deadlines")]
    let waits = attributes.set_on_thread() || start_by.is_some();
    if !waits {
        return Ok(crate::spawn_sized(role, attributes.stack_bytes, body)?);
    }
    let (told, on_thread) = carry(attributes, body)?;
    let thread = crate::spawn_sized(role, attributes.stack_bytes, move || {
        let told = on_thread.told();
        if told.tell(told.attributes.apply_here()) {
            on_thread.run();
        }
    })?;
    #[cfg(not(feature = "thread-deadlines"))]
    let answered = told.answer();
    #[cfg(feature = "thread-deadlines")]
    let answered = told.answer(start_by);
    match answered {
        Ok(()) => Ok(thread),
        // The thread may not have been given a CPU yet, so nothing waits for it: dropped, it is
        // detached, and its record goes back as it ends.
        #[cfg(feature = "thread-deadlines")]
        Err(AttributeRefused::TimedOut) => Err(AttributeRefused::TimedOut),
        Err(refused) => {
            thread.join();
            Err(refused)
        }
    }
}

/// A POSIX host's.
#[cfg(unix)]
mod posix_host {
    use super::{AttributeRefused, SchedulingPolicy, ThreadPriority};

    /// Whether `pthread_attr_setstacksize` takes `bytes`, which it refuses below the host's least.
    pub(super) fn check_stack(bytes: usize) -> Result<(), AttributeRefused> {
        // SAFETY: a zeroed attribute object is the room `pthread_attr_init` writes; it is
        // destroyed once, after its one use.
        unsafe {
            let mut attr: libc::pthread_attr_t = core::mem::zeroed();
            if libc::pthread_attr_init(&mut attr) != 0 {
                return Err(AttributeRefused::NoThread);
            }
            let set = libc::pthread_attr_setstacksize(&mut attr, bytes);
            libc::pthread_attr_destroy(&mut attr);
            if set == 0 {
                Ok(())
            } else {
                Err(AttributeRefused::OutOfRange)
            }
        }
    }

    /// POSIX's policy of `policy`; `None` for the time-sharing scheduler's own scale.
    fn posix_policy(policy: SchedulingPolicy) -> Option<libc::c_int> {
        match policy {
            SchedulingPolicy::System => None,
            SchedulingPolicy::Fifo => Some(libc::SCHED_FIFO),
            SchedulingPolicy::RoundRobin => Some(libc::SCHED_RR),
        }
    }

    pub(super) fn check_priority(priority: ThreadPriority) -> Result<(), AttributeRefused> {
        let Some(policy) = posix_policy(priority.policy) else {
            return nice::check(priority.level);
        };
        // SAFETY: no memory; any thread.
        let (least, most) = unsafe {
            (
                libc::sched_get_priority_min(policy),
                libc::sched_get_priority_max(policy),
            )
        };
        if least < 0 || most < 0 {
            return Err(AttributeRefused::Unsupported);
        }
        if (least..=most).contains(&priority.level) {
            Ok(())
        } else {
            Err(AttributeRefused::OutOfRange)
        }
    }

    pub(super) fn set_priority_here(priority: ThreadPriority) -> Result<(), AttributeRefused> {
        let Some(policy) = posix_policy(priority.policy) else {
            return nice::set_here(priority.level);
        };
        // SAFETY: a zeroed `sched_param` is a valid one, of which these policies read the level.
        let mut param: libc::sched_param = unsafe { core::mem::zeroed() };
        param.sched_priority = priority.level;
        // SAFETY: the calling thread's own handle and a live parameter the call reads.
        match unsafe { libc::pthread_setschedparam(libc::pthread_self(), policy, &param) } {
            0 => Ok(()),
            libc::EINVAL => Err(AttributeRefused::OutOfRange),
            libc::ENOTSUP => Err(AttributeRefused::Unsupported),
            _ => Err(AttributeRefused::NotPermitted),
        }
    }

    /// The calling thread's `errno`.
    #[cfg(target_os = "linux")]
    fn errno() -> libc::c_int {
        // SAFETY: the calling thread's `errno`, which lives as long as the thread.
        unsafe { *libc::__errno_location() }
    }

    /// The calling thread's `errno`.
    #[cfg(target_os = "android")]
    fn errno() -> libc::c_int {
        // SAFETY: the calling thread's `errno`, which lives as long as the thread.
        unsafe { *libc::__errno() }
    }

    /// The time-sharing scheduler's scale on Linux and Android: a thread's own nice value, which
    /// `setpriority` sets by the thread's number there.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    mod nice {
        use super::{errno, AttributeRefused};

        pub(super) fn check(level: i32) -> Result<(), AttributeRefused> {
            if (-20..=19).contains(&level) {
                Ok(())
            } else {
                Err(AttributeRefused::OutOfRange)
            }
        }

        pub(super) fn set_here(level: i32) -> Result<(), AttributeRefused> {
            // SAFETY: no memory; any thread.
            let thread = unsafe { libc::syscall(libc::SYS_gettid) };
            let Ok(thread) = libc::id_t::try_from(thread) else {
                return Err(AttributeRefused::Unsupported);
            };
            // SAFETY: no memory; the calling thread's own number.
            if unsafe { libc::setpriority(libc::PRIO_PROCESS, thread, level) } == 0 {
                return Ok(());
            }
            match errno() {
                libc::EINVAL => Err(AttributeRefused::OutOfRange),
                _ => Err(AttributeRefused::NotPermitted),
            }
        }
    }

    /// Another POSIX host sets no nice value on one thread.
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    mod nice {
        use super::AttributeRefused;

        pub(super) fn check(_level: i32) -> Result<(), AttributeRefused> {
            Err(AttributeRefused::Unsupported)
        }

        pub(super) fn set_here(_level: i32) -> Result<(), AttributeRefused> {
            Err(AttributeRefused::Unsupported)
        }
    }

    pub(super) use cpus::{check_affinity, set_affinity_here};

    /// The CPUs of a thread on Linux and Android: a set of the kernel's, one bit a CPU in words of
    /// a C `long`, read and written whole as `cpu_set_t` is (1024 CPUs), of which a stated mask
    /// names the first 64.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    mod cpus {
        use super::{errno, AttributeRefused};

        type Word = libc::c_ulong;
        /// The bits of a word.
        const WORD_BITS: usize = Word::BITS as usize;
        /// A set as `cpu_set_t` holds it.
        type Set = [Word; 1024 / WORD_BITS];

        fn set_of(mask: u64) -> Set {
            let mut set: Set = [0; 1024 / WORD_BITS];
            for cpu in (0..64).filter(|cpu| mask & (1 << cpu) != 0) {
                if let Some(word) = set.get_mut(cpu / WORD_BITS) {
                    *word |= 1 << (cpu % WORD_BITS);
                }
            }
            set
        }

        /// The first 64 CPUs of `set`.
        fn mask_of(set: &Set) -> u64 {
            (0..64)
                .filter(|cpu| {
                    set.get(cpu / WORD_BITS)
                        .is_some_and(|word| word & (1 << (cpu % WORD_BITS)) != 0)
                })
                .fold(0, |mask, cpu| mask | (1 << cpu))
        }

        /// The first 64 CPUs the calling thread may run on.
        pub(in super::super) fn allowed_here() -> Option<u64> {
            let mut set: Set = [0; 1024 / WORD_BITS];
            // SAFETY: a live set of the size passed, laid as `cpu_set_t` is, which the call writes.
            let read = unsafe {
                libc::sched_getaffinity(
                    0,
                    core::mem::size_of::<Set>(),
                    set.as_mut_ptr().cast::<libc::cpu_set_t>(),
                )
            };
            (read == 0).then(|| mask_of(&set))
        }

        /// A mask that names a CPU the calling thread may not run on is refused: its thread would
        /// be left off that CPU without a word.
        pub(in super::super) fn check_affinity(mask: u64) -> Result<(), AttributeRefused> {
            let allowed = allowed_here().ok_or(AttributeRefused::Unsupported)?;
            if mask & !allowed == 0 {
                Ok(())
            } else {
                Err(AttributeRefused::OutOfRange)
            }
        }

        /// Set the calling thread's CPUs to `mask`, and read them back: a CPU the system left out
        /// (taken from the process since) is refused as one out of range.
        pub(in super::super) fn set_affinity_here(mask: u64) -> Result<(), AttributeRefused> {
            let set = set_of(mask);
            // SAFETY: a live set of the size passed, laid as `cpu_set_t` is, which the call reads.
            let made = unsafe {
                libc::sched_setaffinity(
                    0,
                    core::mem::size_of::<Set>(),
                    set.as_ptr().cast::<libc::cpu_set_t>(),
                )
            };
            if made != 0 {
                return Err(match errno() {
                    libc::EINVAL => AttributeRefused::OutOfRange,
                    _ => AttributeRefused::NotPermitted,
                });
            }
            if allowed_here() == Some(mask) {
                Ok(())
            } else {
                Err(AttributeRefused::OutOfRange)
            }
        }
    }

    /// Another POSIX host has no call that pins a thread to CPUs.
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    mod cpus {
        use super::AttributeRefused;

        pub(in super::super) fn check_affinity(_mask: u64) -> Result<(), AttributeRefused> {
            Err(AttributeRefused::Unsupported)
        }

        pub(in super::super) fn set_affinity_here(_mask: u64) -> Result<(), AttributeRefused> {
            Err(AttributeRefused::Unsupported)
        }
    }

    #[cfg(all(test, any(target_os = "linux", target_os = "android")))]
    pub(super) use cpus::allowed_here;
}

/// Windows's.
#[cfg(windows)]
mod windows_host {
    use super::{AttributeRefused, SchedulingPolicy, ThreadPriority};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThread, GetProcessAffinityMask, SetThreadAffinityMask,
        SetThreadPriority,
    };

    /// The levels `SetThreadPriority` takes: idle, lowest to highest, time critical.
    const LEVELS: [i32; 7] = [-15, -2, -1, 0, 1, 2, 15];

    /// The system rounds a stack up to its granularity, so it takes every size.
    pub(super) fn check_stack(_bytes: usize) -> Result<(), AttributeRefused> {
        Ok(())
    }

    pub(super) fn check_priority(priority: ThreadPriority) -> Result<(), AttributeRefused> {
        match priority.policy {
            SchedulingPolicy::System if LEVELS.contains(&priority.level) => Ok(()),
            SchedulingPolicy::System => Err(AttributeRefused::OutOfRange),
            SchedulingPolicy::Fifo | SchedulingPolicy::RoundRobin => {
                Err(AttributeRefused::Unsupported)
            }
        }
    }

    pub(super) fn set_priority_here(priority: ThreadPriority) -> Result<(), AttributeRefused> {
        check_priority(priority)?;
        // SAFETY: the calling thread's pseudo-handle, which is never closed.
        if unsafe { SetThreadPriority(GetCurrentThread(), priority.level) } == 0 {
            Err(AttributeRefused::NotPermitted)
        } else {
            Ok(())
        }
    }

    /// The process's affinity mask, which a thread's must lie within.
    fn process_mask() -> Option<usize> {
        let (mut process, mut system) = (0usize, 0usize);
        // SAFETY: the calling process's pseudo-handle, never closed, and two live words.
        let read =
            unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut process, &mut system) };
        (read != 0).then_some(process)
    }

    pub(super) fn check_affinity(mask: u64) -> Result<(), AttributeRefused> {
        let mask = usize::try_from(mask).map_err(|_| AttributeRefused::OutOfRange)?;
        let allowed = process_mask().ok_or(AttributeRefused::Unsupported)?;
        if mask & !allowed == 0 {
            Ok(())
        } else {
            Err(AttributeRefused::OutOfRange)
        }
    }

    pub(super) fn set_affinity_here(mask: u64) -> Result<(), AttributeRefused> {
        let mask = usize::try_from(mask).map_err(|_| AttributeRefused::OutOfRange)?;
        // SAFETY: the calling thread's pseudo-handle, never closed.
        if unsafe { SetThreadAffinityMask(GetCurrentThread(), mask) } == 0 {
            Err(AttributeRefused::OutOfRange)
        } else {
            Ok(())
        }
    }
}

/// An image's build: its kernel starts a thread by the image's call, so no attribute is set here.
#[cfg(not(any(unix, windows)))]
mod image_host {
    use super::{AttributeRefused, ThreadPriority};

    pub(super) fn check_stack(_bytes: usize) -> Result<(), AttributeRefused> {
        Err(AttributeRefused::Unsupported)
    }

    pub(super) fn check_affinity(_mask: u64) -> Result<(), AttributeRefused> {
        Err(AttributeRefused::Unsupported)
    }

    pub(super) fn check_priority(_priority: ThreadPriority) -> Result<(), AttributeRefused> {
        Err(AttributeRefused::Unsupported)
    }
}

// The build names its host's module `on_host`.
#[cfg(not(any(unix, windows)))]
use image_host as on_host;
#[cfg(unix)]
use posix_host as on_host;
#[cfg(windows)]
use windows_host as on_host;

#[cfg(all(test, any(target_os = "linux", target_os = "android")))]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc::channel;
    use std::sync::Arc;

    /// What `read` reads on a thread started with `attributes`, or the spawn's refusal.
    fn seen_with<T: Send + 'static>(
        attributes: ThreadAttributes,
        read: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, AttributeRefused> {
        let (tx, rx) = channel();
        let thread = spawn_attributed(None, &attributes, move || {
            let _ = tx.send(read());
        })?;
        let seen = rx.recv().expect("the body ran and answered");
        thread.join();
        Ok(seen)
    }

    /// The calling thread's own nice value.
    fn nice_here() -> i32 {
        // SAFETY: no memory; any thread.
        let thread = unsafe { libc::syscall(libc::SYS_gettid) };
        // SAFETY: no memory; the calling thread's own number.
        unsafe { libc::getpriority(libc::PRIO_PROCESS, thread as libc::id_t) }
    }

    /// The calling thread's stack size, as the C library reports it.
    fn stack_here() -> usize {
        // SAFETY: a zeroed attribute object is the room the call writes, destroyed once after.
        unsafe {
            let mut attr: libc::pthread_attr_t = core::mem::zeroed();
            assert_eq!(libc::pthread_getattr_np(libc::pthread_self(), &mut attr), 0);
            let mut size = 0usize;
            assert_eq!(libc::pthread_attr_getstacksize(&attr, &mut size), 0);
            libc::pthread_attr_destroy(&mut attr);
            size
        }
    }

    /// A thread given one CPU runs on it alone. Turned red by a mask not set on the thread
    /// (`ThreadAttributes::apply_here`), or one set as another CPU (`cpus::set_of`).
    #[test]
    fn a_thread_runs_on_the_cpus_it_is_given() {
        let allowed = on_host::allowed_here().expect("the host reads a thread's CPUs");
        assert_ne!(
            allowed, 0,
            "CONTROL: the test runs on a CPU of the first 64"
        );
        let last = 63 - allowed.leading_zeros();
        let given = 1u64 << last;
        let attributes = ThreadAttributes {
            affinity: given,
            ..ThreadAttributes::HOST
        };
        assert_eq!(
            seen_with(attributes, on_host::allowed_here),
            Ok(Some(given))
        );
        assert_eq!(
            on_host::allowed_here(),
            Some(allowed),
            "the spawning thread keeps its own"
        );
    }

    /// A thread is made with the stack it is given, not the host's default. Turned red by a
    /// stack not passed to the system (`spawn_sized`), whose default is megabytes.
    #[test]
    fn a_thread_is_made_with_the_stack_it_is_given() {
        const STACK: usize = 256 * 1024;
        let attributes = ThreadAttributes {
            stack_bytes: STACK,
            ..ThreadAttributes::HOST
        };
        let size = seen_with(attributes, stack_here).expect("the host takes the stack");
        assert!(
            (STACK - 64 * 1024..STACK + 64 * 1024).contains(&size),
            "a stack of {size} bytes for {STACK} asked"
        );
    }

    /// A thread given a nice value runs at it, its maker keeping its own. Turned red by a
    /// priority not set on the thread, or set on the process.
    #[test]
    fn a_thread_takes_the_nice_value_it_is_given() {
        let before = nice_here();
        let level = (before + 3).min(19);
        assert_ne!(
            level, before,
            "CONTROL: the test does not run at the lowest priority"
        );
        let attributes = ThreadAttributes {
            priority: Some(ThreadPriority {
                policy: SchedulingPolicy::System,
                level,
            }),
            ..ThreadAttributes::HOST
        };
        assert_eq!(seen_with(attributes, nice_here), Ok(level));
        assert_eq!(nice_here(), before, "the spawning thread keeps its own");
    }

    /// What the host does not take is refused before a thread is made, the body dropped unrun.
    /// Turned red by a check that lets a value through (`ThreadAttributes::check`), or a spawn
    /// that makes the thread before it.
    #[test]
    fn what_the_host_does_not_take_is_refused_before_a_thread_is_made() {
        let ran = Arc::new(AtomicBool::new(false));
        let refused = |attributes: ThreadAttributes| {
            let ran = Arc::clone(&ran);
            spawn_attributed(None, &attributes, move || ran.store(true, Ordering::SeqCst))
                .map(Thread::join)
        };
        // SAFETY: no memory; any thread.
        let most = unsafe { libc::sched_get_priority_max(libc::SCHED_FIFO) };
        for (priority, why) in [
            ((SchedulingPolicy::System, 20), "a nice value past 19"),
            ((SchedulingPolicy::System, -21), "a nice value before -20"),
            (
                (SchedulingPolicy::Fifo, most + 1),
                "a level past the policy's most",
            ),
            (
                (SchedulingPolicy::RoundRobin, -1),
                "a level before the policy's least",
            ),
        ] {
            let attributes = ThreadAttributes {
                priority: Some(ThreadPriority {
                    policy: priority.0,
                    level: priority.1,
                }),
                ..ThreadAttributes::HOST
            };
            assert_eq!(
                attributes.check(),
                Err(AttributeRefused::OutOfRange),
                "{why}"
            );
            assert_eq!(
                refused(attributes),
                Err(AttributeRefused::OutOfRange),
                "{why}"
            );
        }
        let stack = ThreadAttributes {
            stack_bytes: 1,
            ..ThreadAttributes::HOST
        };
        assert_eq!(
            refused(stack),
            Err(AttributeRefused::OutOfRange),
            "a stack of one byte"
        );
        let allowed = on_host::allowed_here().expect("the host reads a thread's CPUs");
        if allowed != u64::MAX {
            let outside = ThreadAttributes {
                affinity: !allowed & !(!allowed - 1),
                ..ThreadAttributes::HOST
            };
            assert_eq!(
                refused(outside),
                Err(AttributeRefused::OutOfRange),
                "a CPU the thread may not run on"
            );
        }
        assert!(!ran.load(Ordering::SeqCst), "a refused thread ran its body");
    }

    /// A heap that fills up at any allocation of a start with an attribute to set refuses the start
    /// as one with no room, its body dropped unrun; the CONTROL is the start with room for all, whose
    /// body runs. Turned red by an allocation that ends the program when it is refused, a refusal of
    /// another name, or a body kept.
    #[test]
    fn a_start_with_attributes_answers_a_heap_that_fills_up_at_each_allocation() {
        let allowed = on_host::allowed_here().expect("the host reads a thread's CPUs");
        let attributes = ThreadAttributes {
            affinity: allowed,
            ..ThreadAttributes::HOST
        };
        let ran = Arc::new(AtomicBool::new(false));
        let mut given = 0;
        let thread = loop {
            let on_thread = Arc::clone(&ran);
            let body = move || on_thread.store(true, Ordering::SeqCst);
            match crate::tests::refused_past(given, || spawn_attributed(None, &attributes, body)) {
                Ok(thread) => break thread,
                Err(refused) => assert_eq!(refused, AttributeRefused::NoRoom, "{given} given"),
            }
            assert_eq!(
                Arc::strong_count(&ran),
                1,
                "{given} given: the body is gone"
            );
            assert!(!ran.load(Ordering::SeqCst), "{given} given: unrun");
            given += 1;
            assert!(given < 64, "a start asks for a few allocations");
        };
        thread.join();
        assert!(ran.load(Ordering::SeqCst), "CONTROL: room for all");
        assert!(given > 0, "a start asks the heap");
    }

    /// A carried body is run once or let go of unrun, what it holds let go of once either way, and
    /// what is told beside it stands for the spawn after. Turned red by a run that lets go of it
    /// twice or not at all (`OnThread::run`), or a body run as it is let go of.
    #[test]
    fn a_carried_body_is_run_once_or_let_go_of_unrun() {
        for run in [true, false] {
            let held = Arc::new(AtomicBool::new(false));
            let in_body = Arc::clone(&held);
            let body = move || in_body.store(true, Ordering::SeqCst);
            let carried = carry(&ThreadAttributes::HOST, body);
            let (told, on_thread) = carried.expect("the heap has room");
            assert_eq!(Arc::strong_count(&held), 2, "CONTROL: the body holds it");
            if run {
                on_thread.run();
            } else {
                drop(on_thread);
            }
            assert_eq!(held.load(Ordering::SeqCst), run);
            assert_eq!(told.holders.load(Ordering::SeqCst), 1, "the spawn's");
            assert_eq!(Arc::strong_count(&held), 1, "let go of once");
        }
    }

    /// A real-time policy the host refuses to the process leaves the body unrun, and one it takes
    /// is the thread's. Turned red by a body run whatever the host answered (`Told::tell`), or a
    /// policy set on another thread.
    #[test]
    fn a_body_runs_only_where_the_host_took_every_attribute() {
        // SAFETY: no memory; any thread.
        let least = unsafe { libc::sched_get_priority_min(libc::SCHED_FIFO) };
        let attributes = ThreadAttributes {
            priority: Some(ThreadPriority {
                policy: SchedulingPolicy::Fifo,
                level: least,
            }),
            ..ThreadAttributes::HOST
        };
        let ran = Arc::new(AtomicBool::new(false));
        let on_thread = Arc::clone(&ran);
        let started = seen_with(attributes, move || {
            on_thread.store(true, Ordering::SeqCst);
            let mut policy = 0;
            // SAFETY: a zeroed `sched_param` is a valid one, which the call writes.
            let mut param: libc::sched_param = unsafe { core::mem::zeroed() };
            // SAFETY: the calling thread's own handle and two live words.
            unsafe { libc::pthread_getschedparam(libc::pthread_self(), &mut policy, &mut param) };
            (policy, param.sched_priority)
        });
        match started {
            Ok(read) => {
                assert_eq!(read, (libc::SCHED_FIFO, least));
                assert!(ran.load(Ordering::SeqCst));
            }
            Err(refused) => {
                assert_eq!(refused, AttributeRefused::NotPermitted);
                assert!(!ran.load(Ordering::SeqCst), "the body ran past a refusal");
            }
        }
    }

    /// The calling thread's name, as Linux reads it.
    fn name_here() -> [u8; THREAD_NAME_BYTES] {
        let mut name = [0u8; THREAD_NAME_BYTES];
        // SAFETY: 16 writable bytes, which the call fills with the calling thread's NUL-ended
        // name.
        unsafe { libc::prctl(libc::PR_GET_NAME, name.as_mut_ptr()) };
        name
    }

    /// A thread given a name has it before its body runs, whether it sets nothing else on itself
    /// or its CPUs too, and one given none keeps its maker's. Turned red by a name not given on
    /// the thread (`ThreadName::give_here` in `spawn_told`), or one given another thread.
    #[test]
    fn a_thread_has_the_name_it_is_given_before_its_body_runs() {
        let maker = name_here();
        assert_eq!(
            seen_with(ThreadAttributes::HOST, name_here),
            Ok(maker),
            "CONTROL: a thread with no name keeps its maker's"
        );
        let mut whole = [0u8; THREAD_NAME_BYTES];
        whole[..15].copy_from_slice(b"wz-named-task-0");
        assert_ne!(maker, whole, "CONTROL: the maker has another name");
        let named = ThreadAttributes {
            name: ThreadName::new(b"wz-named-task-0").expect("15 printable bytes"),
            ..ThreadAttributes::HOST
        };
        assert!(!named.is_host());
        assert_eq!(seen_with(named, name_here), Ok(whole), "a name alone");
        let allowed = on_host::allowed_here().expect("the host reads a thread's CPUs");
        let placed = ThreadAttributes {
            affinity: 1u64 << (63 - allowed.leading_zeros()),
            ..named
        };
        assert_eq!(
            seen_with(placed, name_here),
            Ok(whole),
            "a name beside an attribute the thread sets on itself"
        );
    }

    /// A stated name is the thread's whole name: a role given beside it numbers none of its own.
    /// Turned red by a spawn that hands the role on with a name stated (`spawn_told`).
    #[cfg(feature = "thread-names")]
    #[test]
    fn a_stated_name_is_kept_over_the_role_given_beside_it() {
        static ROLE: ThreadRole = ThreadRole::new("zext-role");
        let named = ThreadAttributes {
            name: ThreadName::new(b"wz-own").expect("printable and short"),
            ..ThreadAttributes::HOST
        };
        let (tx, rx) = channel();
        let thread = spawn_attributed(Some(&ROLE), &named, move || {
            let _ = tx.send(name_here());
        })
        .expect("a name alone is never refused");
        let seen = rx.recv().expect("the body ran and answered");
        thread.join();
        assert_eq!(&seen[..7], b"wz-own\0");
    }

    /// Nothing stated starts a thread as any spawn does. Turned red by a host thread refused, or
    /// a body that does not run.
    #[test]
    fn nothing_stated_is_a_thread_of_the_host() {
        assert!(ThreadAttributes::HOST.is_host());
        assert_eq!(ThreadAttributes::HOST.check(), Ok(()));
        assert_eq!(seen_with(ThreadAttributes::HOST, || 7), Ok(7));
    }

    /// A spawn that gives up at its deadline before the thread told it anything withdraws the
    /// start, so the thread runs nothing when it tells; one told first is taken whatever the
    /// clock reads. Turned red by an answer that never gives up (`Told::answer`), or a tell that
    /// runs the body past a withdrawal (`Told::tell`).
    #[cfg(feature = "thread-deadlines")]
    #[test]
    fn a_start_given_up_at_its_deadline_runs_nothing_of_its_body() {
        let told = || carry(&ThreadAttributes::HOST, || ()).expect("the heap has room");
        let (late, _unrun) = told();
        assert_eq!(
            late.answer(Some(crate::monotonic_ns())),
            Err(AttributeRefused::TimedOut)
        );
        assert!(
            !late.tell(Ok(())),
            "a thread told after the spawn gave up ran its body"
        );
        assert_eq!(late.answer(None), Err(AttributeRefused::TimedOut));
        let (first, _unrun) = told();
        assert!(
            first.tell(Ok(())),
            "CONTROL: a thread told first runs its body"
        );
        assert_eq!(first.answer(Some(0)), Ok(()));
    }

    /// A start with a deadline and nothing stated waits for the thread to begin, and the body
    /// runs. Turned red by a deadline that sends the spawn past the thread's word, or one that
    /// withdraws a thread that began in time.
    #[cfg(feature = "thread-deadlines")]
    #[test]
    fn a_thread_started_by_a_deadline_runs_its_body() {
        let (tx, rx) = channel();
        let by = crate::monotonic_ns() + 10_000_000_000;
        let thread = spawn_attributed_by(None, &ThreadAttributes::HOST, by, move || {
            let _ = tx.send(7);
        })
        .expect("a thread begins within ten seconds");
        assert_eq!(rx.recv(), Ok(7));
        thread.join();
    }

    /// A join that gives up at its deadline hands the thread back while it runs, and a later
    /// one joins it once it ends. Turned red by a join past the deadline that waits on
    /// (`Thread::join_by`), or one that never sees the thread end (`enter`'s wake).
    #[cfg(feature = "thread-deadlines")]
    #[test]
    fn a_join_gives_up_at_its_deadline_and_a_later_one_joins() {
        let (tx, rx) = channel::<()>();
        let thread = spawn_attributed(None, &ThreadAttributes::HOST, move || {
            let _ = rx.recv();
        })
        .expect("a thread of the host");
        let asked = crate::monotonic_ns();
        let Err(thread) = thread.join_by(asked + 20_000_000) else {
            panic!("joined a thread still waiting for its word");
        };
        assert!(
            crate::monotonic_ns() >= asked + 20_000_000,
            "gave up before the deadline"
        );
        drop(tx);
        assert!(
            thread
                .join_by(crate::monotonic_ns() + 10_000_000_000)
                .is_ok(),
            "a thread that ended is joined"
        );
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;

    /// A name of printable ASCII up to the room less its NUL is copied whole, empty is none, and
    /// a longer one or one holding another byte is refused. Turned red by a name cut instead of
    /// refused, a NUL or a byte past ASCII let in (`ThreadName::new`), or an empty one stated.
    #[test]
    fn a_name_is_copied_whole_or_refused() {
        let none = ThreadName::new(b"").expect("empty is none");
        assert_eq!(none, ThreadName::NONE);
        assert!(!none.is_stated());
        assert_eq!(none.as_bytes(), b"");
        let longest = b"wz name ~15 B.!";
        assert_eq!(longest.len(), THREAD_NAME_BYTES - 1);
        let taken = ThreadName::new(longest).expect("15 printable bytes");
        assert!(taken.is_stated());
        assert_eq!(taken.as_bytes(), longest);
        for (text, why) in [
            (&b"wz-name-of-16-B!"[..], "a 16th byte, the NUL's room"),
            (&b"wz\nname"[..], "a control byte"),
            (&b"wz\0name"[..], "a NUL inside"),
            (&b"wz-\xc3\xa9"[..], "a byte past ASCII"),
        ] {
            assert_eq!(
                ThreadName::new(text),
                Err(AttributeRefused::OutOfRange),
                "{why}"
            );
        }
    }

    /// A name is an attribute stated, which a host that names no thread leaves out and none
    /// refuses. Turned red by attributes with a name read as nothing stated (`is_host`), a name
    /// kept by `unnamed`, or one refused by `check`.
    #[test]
    fn a_name_is_stated_and_never_refused() {
        let named = ThreadAttributes {
            name: ThreadName::new(b"wz-task").expect("printable and short"),
            ..ThreadAttributes::HOST
        };
        assert!(!named.is_host());
        assert_eq!(named.check(), Ok(()));
        assert_eq!(named.unnamed(), ThreadAttributes::HOST);
        let placed = ThreadAttributes {
            stack_bytes: 1 << 20,
            ..named
        };
        assert!(!placed.unnamed().is_host(), "a stack stays stated");
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::vec::Vec;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetThreadDescription, GetThreadPriority,
    };

    /// The calling thread's description, its units as bytes; empty where it has none.
    fn description_here() -> Vec<u8> {
        let mut text: *mut u16 = core::ptr::null_mut();
        // SAFETY: the calling thread's pseudo-handle and a live local the call writes.
        let read = unsafe { GetThreadDescription(GetCurrentThread(), &mut text) };
        assert!(
            read >= 0 && !text.is_null(),
            "the description is read: {read:#x}"
        );
        let mut units = Vec::new();
        // SAFETY: the system's NUL-ended text, read up to its NUL and given back once below.
        unsafe {
            let mut at = text;
            while *at != 0 {
                units.push(u8::try_from(*at).unwrap_or(b'?'));
                at = at.add(1);
            }
            LocalFree(text.cast());
        }
        units
    }

    /// A thread given a stack runs its body, and one given a name too has it as its description
    /// before its body runs, beside a control given neither. Turned red by a sized start that
    /// hands its entry anything but the waiter the entry reads its parameter as (the process
    /// ends in an access violation), or by a name not given (`name_this_thread`).
    #[test]
    fn a_thread_given_a_stack_and_a_name_runs_its_body_under_the_name() {
        let seen = |attributes: ThreadAttributes| {
            let (tx, rx) = channel();
            let thread = spawn_attributed(None, &attributes, move || {
                let _ = tx.send(description_here());
            })
            .expect("Windows makes the thread");
            let seen = rx.recv().expect("the body ran");
            thread.join();
            seen
        };
        assert_eq!(
            seen(ThreadAttributes::HOST),
            Vec::<u8>::new(),
            "the control"
        );
        let sized = ThreadAttributes {
            stack_bytes: 256 * 1024,
            ..ThreadAttributes::HOST
        };
        assert_eq!(seen(sized), Vec::<u8>::new(), "a stack alone");
        let named = ThreadAttributes {
            name: ThreadName::new(b"wz-named-task").expect("printable and short"),
            ..sized
        };
        assert_eq!(seen(named), b"wz-named-task".to_vec());
    }

    /// A thread given a level of Windows's scheduler runs at it, and a policy Windows has no form
    /// of is refused. Turned red by a level not set on the thread, or a POSIX policy let through.
    #[test]
    fn a_thread_takes_the_level_it_is_given_and_a_posix_policy_is_refused() {
        let (tx, rx) = channel();
        let attributes = ThreadAttributes {
            priority: Some(ThreadPriority {
                policy: SchedulingPolicy::System,
                level: -1,
            }),
            ..ThreadAttributes::HOST
        };
        let thread = spawn_attributed(None, &attributes, move || {
            // SAFETY: the calling thread's pseudo-handle, never closed.
            let _ = tx.send(unsafe { GetThreadPriority(GetCurrentThread()) });
        })
        .expect("Windows takes the level");
        assert_eq!(rx.recv(), Ok(-1));
        thread.join();
        let fifo = ThreadAttributes {
            priority: Some(ThreadPriority {
                policy: SchedulingPolicy::Fifo,
                level: 1,
            }),
            ..ThreadAttributes::HOST
        };
        assert_eq!(fifo.check(), Err(AttributeRefused::Unsupported));
        assert_eq!(
            spawn_attributed(None, &fifo, || {}).map(Thread::join),
            Err(AttributeRefused::Unsupported)
        );
    }
}
