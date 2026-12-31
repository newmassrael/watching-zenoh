// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The node's resource snapshot, taken and read from C (the sampled snapshot of the observation
//! plane).
//!
//! The node does not sample on its own: the program polls ([`poll`]), the sampler takes a snapshot
//! when its period has passed, and the program reads the latest ([`read_latest`]). A snapshot is
//! the session's received-message count (the engine's own meter), what the program's resource
//! source says about the platform, and the event ring's loss when the build has the ring. A part
//! the source did not measure is not available in the record, whatever the source left in it.
//!
//! The record is versioned and fixed-layout ([`wz_session_core::resource_snapshot`]); it starts
//! with its own layout version and size, so a reader of an older build can tell a newer one.

use alloc::string::String;
use core::ffi::c_void;

use wz_host_sync::{Instant, Mutex, MutexGuard, OnceLock};

use wz_session_core::resource_snapshot::{
    BuildMessageReading, BuildSampler, HeapReading, ResourceReading, Snapshot, HAS_CPU, HAS_HEAP,
    HAS_TASKS,
};

use super::Refusal;
pub use crate::program_closure::DropFn;
use crate::program_closure::{self, Calls, Closure, Holds, Place};

/// The snapshot this build takes: `SNAPSHOT_HISTOGRAM_BUCKETS` buckets.
type BuildSnapshot = Snapshot<{ wz_session_core::caps::SNAPSHOT_HISTOGRAM_BUCKETS }>;

/// What a source writes: the readings it has, and which of them it has. 32 bytes on every target,
/// `struct_size` taking 8 on each.
///
/// `available` is the bits [`AVAILABLE_CPU`], [`AVAILABLE_HEAP`] and [`AVAILABLE_TASKS`]; a field
/// whose bit is clear is not read, whatever the source left in it.
///
/// The library hands the source this struct with `struct_size` set to its bytes and every field
/// zeroed, and the source writes no byte past them. A field is only ever added at the end, so a
/// source compiled before it leaves it unanswered. A reserved byte the source left other than zero,
/// or a bit of `available` this build does not know, is what a later build says there: the whole
/// answer is then no answer, as this build cannot tell what it means.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceReading {
    /// The bytes of the struct the library hands the source.
    pub struct_size: usize,
    /// Zero, and no bytes on a 64-bit target: the rest of the struct lies where it does on every
    /// target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// Which of the readings the source answers.
    pub available: u16,
    /// How much of the time the CPU was busy since the last reading, in thousandths.
    pub cpu_permille: u16,
    /// How many tasks the node runs.
    pub tasks: u16,
    /// Zero.
    pub reserved: u16,
    /// Bytes on the heap in use now.
    pub heap_in_use: u64,
    /// The most bytes there have been in use.
    pub heap_high_water: u64,
}

impl Default for SourceReading {
    /// Nothing answered, sized as this build's struct.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            available: 0,
            cpu_permille: 0,
            tasks: 0,
            reserved: 0,
            heap_in_use: 0,
            heap_high_water: 0,
        }
    }
}

impl SourceReading {
    /// What the source answered, or nothing for an answer this build cannot read whole.
    fn answered(&self) -> ResourceReading {
        const KNOWN: u16 = AVAILABLE_CPU | AVAILABLE_HEAP | AVAILABLE_TASKS;
        if self.available & !KNOWN != 0
            || self.reserved != 0
            || self.reserved_size.iter().any(|byte| *byte != 0)
        {
            return ResourceReading::default();
        }
        let has = |part| self.available & part != 0;
        ResourceReading {
            cpu_permille: has(AVAILABLE_CPU).then_some(self.cpu_permille),
            heap: has(AVAILABLE_HEAP).then_some(HeapReading {
                in_use: self.heap_in_use,
                high_water: self.heap_high_water,
            }),
            tasks: has(AVAILABLE_TASKS).then_some(self.tasks),
            events_dropped: None,
        }
    }
}

/// [`SourceReading`] as a source that takes its context first writes it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ResourceReadingC {
    /// The bytes of the struct the library hands the source.
    pub struct_size: usize,
    /// Which of the readings the source answers.
    pub available: u8,
    pub reserved: u8,
    /// How much of the time the CPU was busy since the last reading, in thousandths.
    pub cpu_permille: u16,
    /// How many tasks the node runs.
    pub tasks: u16,
    pub reserved2: u16,
    /// Bytes on the heap in use now.
    pub heap_in_use: u64,
    /// The most bytes there have been in use.
    pub heap_high_water: u64,
}

impl Default for ResourceReadingC {
    /// Nothing answered, sized as this build's struct.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            available: 0,
            reserved: 0,
            cpu_permille: 0,
            tasks: 0,
            reserved2: 0,
            heap_in_use: 0,
            heap_high_water: 0,
        }
    }
}

impl From<ResourceReadingC> for SourceReading {
    /// The byte beside `available` is the high one of the wider `available`, where a bit set is a
    /// part this build does not know.
    fn from(out: ResourceReadingC) -> Self {
        Self {
            available: u16::from_le_bytes([out.available, out.reserved]),
            cpu_permille: out.cpu_permille,
            tasks: out.tasks,
            reserved: out.reserved2,
            heap_in_use: out.heap_in_use,
            heap_high_water: out.heap_high_water,
            ..Self::default()
        }
    }
}

/// The program's resource source: fills `out` and returns 0, or returns anything else when it
/// cannot answer at all, which takes the snapshot with no part available.
pub type SourceFn = unsafe extern "C" fn(context: *mut c_void, out: *mut ResourceReadingC) -> i8;

/// [`SourceFn`], with the context last.
pub type SourceContextLastFn =
    unsafe extern "C" fn(out: *mut SourceReading, context: *mut c_void) -> i8;

/// A source, in the argument order of the ABI that set it.
#[derive(Clone, Copy)]
pub enum SourceCall {
    /// The context first.
    ContextFirst(SourceFn),
    /// The context last.
    ContextLast(SourceContextLastFn),
}

/// The source answers the CPU use.
pub const AVAILABLE_CPU: u16 = HAS_CPU as u16;
/// The source answers the heap.
pub const AVAILABLE_HEAP: u16 = HAS_HEAP as u16;
/// The source answers the task count.
pub const AVAILABLE_TASKS: u16 = HAS_TASKS as u16;

/// What the source `read` answers called with `context`, a closure's, or nothing for a source that
/// could not.
fn read_source(read: SourceCall, context: *mut c_void) -> ResourceReading {
    // Sized as this build's struct, so a source compiled against a shorter one writes its own
    // prefix and the fields past it stay unanswered.
    let mut out = SourceReading::default();
    // SAFETY: the pointers are to locals that outlive the call; the source is the program's, under
    // the contract of its closure (`Closure::new`).
    let code = unsafe {
        match read {
            SourceCall::ContextFirst(read) => {
                let mut own = ResourceReadingC::default();
                let code = read(context, &mut own);
                out = own.into();
                code
            }
            SourceCall::ContextLast(read) => read(&mut out, context),
        }
    };
    if code == 0 {
        out.answered()
    } else {
        ResourceReading::default()
    }
}

struct Doors {
    sampler: BuildSampler,
    source: Place<SourceCall>,
    origin: Instant,
}

impl Holds for Doors {
    type Call = SourceCall;

    fn calls(&mut self) -> &mut Calls {
        self.source.calls()
    }

    fn holds(&self, registration: u32) -> bool {
        self.source.holds(registration)
    }
}

impl Doors {
    /// Microseconds since the first call, in the 32 bits the sampler compares.
    fn now(&self) -> u32 {
        self.origin.elapsed().as_micros() as u32
    }
}

/// The instruments of the observation plane this image was built with, as the bits of
/// [`feature_bits`](wz_session_core::resource_snapshot::feature_bits): the capabilities of the
/// declaration that this crate has a feature of the same name for. An ABI crate forwards each of
/// its own to this one, so the word is the image's.
fn features() -> u64 {
    wz_session_core::built_feature_bits!()
}

/// The sampler of a node of this image, on the period of `limits`: the doors' own, and that of a
/// session whose admin space samples as it is asked.
pub fn sampler(limits: &wz_session_core::limits::RuntimeLimits) -> BuildSampler {
    BuildSampler::of_limits(limits, features())
}

/// `reading` with the loss of the process's event log, which is the library's to say and not the
/// platform's: a build with the ring states how many events it refused, so a reader of the
/// snapshot is told of a log that is losing events beside the load that may be the reason. No log
/// open is no count, not a count of none.
pub fn with_events_dropped(reading: ResourceReading) -> ResourceReading {
    #[cfg(feature = "event-ring")]
    let reading = ResourceReading {
        events_dropped: super::events::dropped().ok(),
        ..reading
    };
    reading
}

fn doors() -> &'static Mutex<Doors> {
    static DOORS: OnceLock<Mutex<Doors>> = OnceLock::new();
    DOORS.get_or_init(|| {
        Mutex::new(Doors {
            // The doors are the process's and no node's, so they hold no runtime limits of their
            // own: the sampler takes the build's period.
            sampler: sampler(&wz_session_core::limits::RuntimeLimits::BUILD),
            source: Place::new(),
            origin: Instant::now(),
        })
    })
}

fn locked() -> MutexGuard<'static, Doors> {
    doors().lock()
}

/// Set the source [`poll`] asks for the platform's readings, or clear it with no `read`. With none
/// set, a snapshot is still taken, with the message counts and no part of the platform's
/// available.
///
/// The library takes `read`, `drop` and `context` as one closure: `drop`, if any, runs once, after
/// the last read has returned, when another source takes its place or it is cleared, or before this
/// returns where there is no `read`. It runs with no lock of the library held.
///
/// # Safety
/// `read` and `drop` must be safe to call with `context` from any thread, and `context` valid,
/// until `drop` has run; without one, until no read runs after the source was let go of.
pub unsafe fn set_source(read: Option<SourceCall>, drop: Option<DropFn>, context: *mut c_void) {
    // SAFETY: the contract of this function is the closure's.
    let source = read.map(|read| unsafe { Closure::new(read, drop, context) });
    let nothing_to_read = source.is_none();
    let let_go = locked().source.put(source);
    core::mem::drop(let_go);
    if nothing_to_read {
        // SAFETY: as above.
        core::mem::drop(unsafe { Closure::new((), drop, context) });
    }
}

/// Take a snapshot if the build's period has passed since the last, of the messages `messages`
/// says the node has received and whatever the source answers. True when one was taken, false when
/// none was due. The first call takes one.
pub fn poll(messages: impl FnOnce() -> Option<BuildMessageReading>) -> bool {
    let mut due = None;
    // The program's source and the engine's counters are read with no lock of the library held,
    // so a source that calls back into a door does not wait on this one.
    let reading = program_closure::call(
        doors(),
        |doors| {
            let now = doors.now();
            if !doors.sampler.is_due(now) {
                return None;
            }
            due = Some(now);
            doors.source.held()
        },
        read_source,
    );
    let Some(now) = due else {
        return false;
    };
    let reading = reading.unwrap_or_default();
    let reading = with_events_dropped(reading);
    let messages = messages().unwrap_or_else(BuildMessageReading::empty);
    locked().sampler.take(now, reading, messages);
    true
}

/// The most bytes [`read_latest`] writes: the size of a snapshot of the build's
/// `SNAPSHOT_HISTOGRAM_BUCKETS`, which a record of fewer buckets stays under.
pub fn size() -> usize {
    BuildSnapshot::SIZE
}

/// Copy the latest snapshot into `out` and return its length, which its header states with its
/// bucket count. The record is little-endian. [`Refusal::Unavailable`] before the first snapshot,
/// [`Refusal::Full`] when `out` is smaller than [`size`].
pub fn read_latest(out: &mut [u8]) -> Result<usize, Refusal> {
    let doors = locked();
    let Some(latest) = doors.sampler.latest() else {
        return Err(Refusal::Unavailable);
    };
    if out.len() < BuildSnapshot::SIZE {
        return Err(Refusal::Full);
    }
    latest.to_bytes(out).ok_or(Refusal::Full)
}

/// The latest snapshot as the admin space's JSON document, or `None` before the program has taken
/// the first one: the node does not sample on its own, so there is nothing to say until it is
/// asked to.
pub fn latest_json() -> Option<String> {
    let doors = locked();
    let mut text = String::new();
    doors.sampler.latest()?.write_json(&mut text);
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a test's source answers, and what it was handed.
    struct Told {
        code: i8,
        answer: SourceReading,
        handed: usize,
        drops: u32,
    }

    impl Told {
        fn answering(answer: SourceReading) -> Self {
            Self {
                code: 0,
                answer,
                handed: 0,
                drops: 0,
            }
        }

        fn context(&mut self) -> *mut c_void {
            (self as *mut Self).cast()
        }

        fn read(&mut self) -> ResourceReading {
            read_source(SourceCall::ContextLast(answer), self.context())
        }
    }

    /// Writes what it is told past the size it is handed, which it records.
    unsafe extern "C" fn answer(out: *mut SourceReading, context: *mut c_void) -> i8 {
        // SAFETY: the tests hand a `Told` as the context, and the library a whole reading.
        unsafe {
            let told = &mut *context.cast::<Told>();
            told.handed = (*out).struct_size;
            *out = told.answer;
            told.code
        }
    }

    unsafe extern "C" fn dropped(context: *mut c_void) {
        // SAFETY: as in `answer`.
        unsafe { (*context.cast::<Told>()).drops += 1 };
    }

    /// Answers the CPU as a source compiled when the struct ended at `cpu_permille` does,
    /// writing no byte past it.
    unsafe extern "C" fn write_a_shorter_struct(
        out: *mut SourceReading,
        _context: *mut c_void,
    ) -> i8 {
        // SAFETY: the library hands a whole reading.
        unsafe {
            (*out).available = AVAILABLE_CPU;
            (*out).cpu_permille = 250;
        }
        0
    }

    const EVERY_PART: u16 = AVAILABLE_CPU | AVAILABLE_HEAP | AVAILABLE_TASKS;

    fn whole() -> SourceReading {
        SourceReading {
            available: EVERY_PART,
            cpu_permille: 250,
            tasks: 7,
            heap_in_use: 4096,
            heap_high_water: 8192,
            ..Default::default()
        }
    }

    #[test]
    fn the_reading_lies_as_both_headers_declare_it() {
        use core::mem::{offset_of, size_of};
        assert_eq!(offset_of!(SourceReading, struct_size), 0);
        assert_eq!(offset_of!(SourceReading, reserved_size), size_of::<usize>());
        assert_eq!(offset_of!(SourceReading, available), 8);
        assert_eq!(offset_of!(SourceReading, cpu_permille), 10);
        assert_eq!(offset_of!(SourceReading, tasks), 12);
        assert_eq!(offset_of!(SourceReading, reserved), 14);
        assert_eq!(offset_of!(SourceReading, heap_in_use), 16);
        assert_eq!(offset_of!(SourceReading, heap_high_water), 24);
        assert_eq!(size_of::<SourceReading>(), 32);
        assert_eq!(
            offset_of!(ResourceReadingC, available),
            size_of::<usize>(),
            "the one that takes its context first"
        );
    }

    /// A source is handed the bytes of the struct it writes, each part it answers is read, and a
    /// source that says it could not answers nothing, whatever it wrote.
    #[test]
    fn a_source_answers_the_parts_it_says_it_has() {
        let mut told = Told::answering(whole());
        let reading = told.read();
        assert_eq!(told.handed, core::mem::size_of::<SourceReading>());
        assert_eq!((reading.cpu_permille, reading.tasks), (Some(250), Some(7)));
        assert_eq!(
            reading.heap,
            Some(HeapReading {
                in_use: 4096,
                high_water: 8192
            })
        );
        told.answer.available = AVAILABLE_TASKS;
        assert_eq!(told.read().cpu_permille, None);
        assert_eq!(told.read().tasks, Some(7));
        told.code = -1;
        assert_eq!(told.read(), ResourceReading::default());
    }

    /// A source that writes a reserved byte, or a part this build does not know, answers nothing:
    /// what a later build puts there is not read as this one's zero. Turned red by a reading that
    /// passes over either.
    #[test]
    fn a_reserved_byte_or_an_unknown_part_a_source_writes_is_no_answer() {
        assert_eq!(
            Told::answering(whole()).read().cpu_permille,
            Some(250),
            "CONTROL"
        );
        for answer in [
            SourceReading {
                reserved: 1,
                ..whole()
            },
            SourceReading {
                available: EVERY_PART | 0x8,
                ..whole()
            },
            SourceReading {
                available: EVERY_PART | 0x8000,
                ..whole()
            },
            #[cfg(target_pointer_width = "32")]
            SourceReading {
                reserved_size: [0, 0, 0, 1],
                ..whole()
            },
        ] {
            assert_eq!(
                Told::answering(answer).read(),
                ResourceReading::default(),
                "{answer:?}"
            );
        }
    }

    /// The same of a source that takes its context first.
    #[test]
    fn a_source_taking_its_context_first_is_judged_as_the_other() {
        unsafe extern "C" fn first(context: *mut c_void, out: *mut ResourceReadingC) -> i8 {
            // SAFETY: the test hands a reading as the context, and the library a whole one.
            unsafe { *out = *context.cast::<ResourceReadingC>() };
            0
        }
        let answers = |mut told: ResourceReadingC| {
            read_source(
                SourceCall::ContextFirst(first),
                (&raw mut told).cast::<c_void>(),
            )
        };
        let good = ResourceReadingC {
            available: HAS_CPU,
            cpu_permille: 250,
            ..Default::default()
        };
        assert_eq!(answers(good).cpu_permille, Some(250), "CONTROL");
        for told in [
            ResourceReadingC {
                reserved: 1,
                ..good
            },
            ResourceReadingC {
                reserved2: 1,
                ..good
            },
            ResourceReadingC {
                available: HAS_CPU | 0x80,
                ..good
            },
        ] {
            assert_eq!(answers(told), ResourceReading::default());
        }
    }

    #[test]
    fn a_field_past_what_a_source_writes_is_not_answered() {
        let reading = read_source(
            SourceCall::ContextLast(write_a_shorter_struct),
            core::ptr::null_mut(),
        );
        assert_eq!(reading.cpu_permille, Some(250));
        assert_eq!(reading.tasks, None);
        assert_eq!(reading.heap, None);
    }

    /// The process's place for a source: one is let go of as another takes its place, as it is
    /// cleared, and at once where it names no read. Turned red by a drop left out or run twice.
    #[test]
    fn a_source_is_dropped_as_it_leaves_its_place() {
        let mut told = [(); 3].map(|()| Told::answering(whole()));
        let [first, second, unread] = &mut told;
        let read = Some(SourceCall::ContextLast(answer));
        let drops = |told: &Told| told.drops;
        // SAFETY: the contexts are the test's locals, dropped before it returns, and no other test
        // of this crate polls.
        unsafe {
            set_source(read, Some(dropped), first.context());
            assert_eq!(drops(first), 0, "CONTROL: held");
            set_source(read, Some(dropped), second.context());
            assert_eq!((drops(first), drops(second)), (1, 0));
            set_source(None, Some(dropped), unread.context());
            assert_eq!((drops(first), drops(second)), (1, 1));
            assert_eq!(drops(unread), 1, "a source with no read");
            set_source(None, None, core::ptr::null_mut());
        }
        assert_eq!(told.map(|told| told.drops), [1; 3]);
    }
}
