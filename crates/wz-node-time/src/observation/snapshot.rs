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

/// The snapshot this build takes: `SNAPSHOT_HISTOGRAM_BUCKETS` buckets.
type BuildSnapshot = Snapshot<{ wz_session_core::caps::SNAPSHOT_HISTOGRAM_BUCKETS }>;

/// What a source writes: the readings it has, and which of them it has.
///
/// `available` is the bits [`AVAILABLE_CPU`], [`AVAILABLE_HEAP`] and [`AVAILABLE_TASKS`]; a field
/// whose bit is clear is not read, whatever the source left in it.
///
/// The library hands the source this struct with `struct_size` set to its bytes, and the source
/// writes no byte past them. A field is only ever added at the end, so a source compiled before it
/// leaves it as the library set it: zeroed, and so unavailable when it carries a bit of its own.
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

/// The program's resource source: fills `out` and returns 0, or returns anything else when it
/// cannot answer at all, which takes the snapshot with no part available.
pub type SourceFn = unsafe extern "C" fn(context: *mut c_void, out: *mut ResourceReadingC) -> i8;

/// The source answers the CPU use.
pub const AVAILABLE_CPU: u8 = HAS_CPU;
/// The source answers the heap.
pub const AVAILABLE_HEAP: u8 = HAS_HEAP;
/// The source answers the task count.
pub const AVAILABLE_TASKS: u8 = HAS_TASKS;

#[derive(Clone, Copy)]
struct Source {
    read: SourceFn,
    context: *mut c_void,
}

// SAFETY: the program owns the source's thread-safety and the context's lifetime; the context is
// opaque here and only handed back to the source.
unsafe impl Send for Source {}

impl Source {
    /// What the source answers, or nothing for a source that could not.
    ///
    /// # Safety
    /// Under the contract of [`set_source`].
    unsafe fn read(self) -> ResourceReading {
        // Sized as this build's struct, so a source compiled against a shorter one writes its own
        // prefix and the fields past it stay unanswered.
        let mut out = ResourceReadingC::default();
        if (self.read)(self.context, &mut out) != 0 {
            return ResourceReading::default();
        }
        ResourceReading {
            cpu_permille: (out.available & HAS_CPU != 0).then_some(out.cpu_permille),
            heap: (out.available & HAS_HEAP != 0).then_some(HeapReading {
                in_use: out.heap_in_use,
                high_water: out.heap_high_water,
            }),
            tasks: (out.available & HAS_TASKS != 0).then_some(out.tasks),
            events_dropped: None,
        }
    }
}

struct Doors {
    sampler: BuildSampler,
    source: Option<Source>,
    origin: Instant,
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
            source: None,
            origin: Instant::now(),
        })
    })
}

fn locked() -> MutexGuard<'static, Doors> {
    doors().lock()
}

/// Set the source [`poll`] asks for the platform's readings, or clear it with `None`. With none
/// set, a snapshot is still taken, with the message counts and no part of the platform's
/// available.
///
/// # Safety
/// `read` must be safe to call from the thread that calls [`poll`] for as long as it is set, and
/// `context` must stay valid as long.
pub unsafe fn set_source(read: Option<SourceFn>, context: *mut c_void) {
    locked().source = read.map(|read| Source { read, context });
}

/// Take a snapshot if the build's period has passed since the last, of the messages `messages`
/// says the node has received and whatever the source answers. True when one was taken, false when
/// none was due. The first call takes one.
pub fn poll(messages: impl FnOnce() -> Option<BuildMessageReading>) -> bool {
    let (now, source) = {
        let doors = locked();
        let now = doors.now();
        if !doors.sampler.is_due(now) {
            return false;
        }
        (now, doors.source)
    };
    // The program's source and the engine's counters are read with no lock of the library held,
    // so a source that calls back into a door does not wait on this one.
    let reading = match source {
        // SAFETY: the program's source, under the contract of `set_source`.
        Some(source) => unsafe { source.read() },
        None => ResourceReading::default(),
    };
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

    /// Writes into the context the `struct_size` it was handed, and answers nothing.
    unsafe extern "C" fn tell_the_size(context: *mut c_void, out: *mut ResourceReadingC) -> i8 {
        // SAFETY: the tests hand a `usize` as the context, and the library a whole reading.
        unsafe { *context.cast::<usize>() = (*out).struct_size };
        0
    }

    /// Answers the CPU as a source compiled when the struct ended at `cpu_permille` does,
    /// writing no byte past it.
    unsafe extern "C" fn write_a_shorter_struct(
        _context: *mut c_void,
        out: *mut ResourceReadingC,
    ) -> i8 {
        // SAFETY: the library hands a whole reading.
        unsafe {
            (*out).available = HAS_CPU;
            (*out).cpu_permille = 250;
        }
        0
    }

    #[test]
    fn the_size_is_the_first_field_and_the_readings_follow_it() {
        assert_eq!(core::mem::offset_of!(ResourceReadingC, struct_size), 0);
        assert_eq!(
            core::mem::offset_of!(ResourceReadingC, available),
            core::mem::size_of::<usize>()
        );
    }

    #[test]
    fn a_source_is_handed_the_bytes_of_the_struct_it_writes() {
        let mut handed = 0usize;
        let source = Source {
            read: tell_the_size,
            context: (&mut handed as *mut usize).cast(),
        };
        // SAFETY: the source reads only the struct it is handed and the `usize` above.
        let reading = unsafe { source.read() };
        assert_eq!(handed, core::mem::size_of::<ResourceReadingC>());
        assert_eq!(reading, ResourceReading::default(), "nothing was answered");
    }

    #[test]
    fn a_field_past_what_a_source_writes_is_not_answered() {
        let source = Source {
            read: write_a_shorter_struct,
            context: core::ptr::null_mut(),
        };
        // SAFETY: the source writes a prefix of the struct it is handed.
        let reading = unsafe { source.read() };
        assert_eq!(reading.cpu_permille, Some(250));
        assert_eq!(reading.tasks, None);
        assert_eq!(reading.heap, None);
    }
}
