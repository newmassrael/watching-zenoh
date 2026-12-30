// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Windows host's serial line: a COM port set as zenoh-pico sets a tty.
//!
//! [`WindowsSerialLine`] is the line `wz_runtime_coop::serial_link` is written against
//! ([`SerialDevice`]), and [`WindowsSerialOpen`] what a stack opens it with ([`SerialOpen`]), as
//! the POSIX half's `PosixSerialLine` and `PosixSerialOpen` are on Linux. The port is set as
//! zenoh-pico's POSIX tty sets its line
//! (`vendor/zenoh-pico/src/link/transport/serial/tty_posix.c` @ `_z_posix_tty_open_impl`): binary,
//! eight data bits, no parity, one stop bit, no hardware or software flow control, the speed out
//! of the same table, and both queues thrown away. zenoh-pico has no Windows serial line; upstream
//! zenoh's opens a COM port through the `serialport` crate
//! (`io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `let mut port = ZSerial::new(path.clone(), baud_rate, exclusive).map_err(|e| {`),
//! which names a port `\\.\<name>` when its name does not already, as [`WindowsSerialLine::open`]
//! does, so `serial/COM3` and `serial/\\.\COM10` both reach their port.
//!
//! A COM port is held by one opener at a time on Windows whatever is asked (it is opened with no
//! sharing), as upstream's port on Windows is: the locator's `exclusive` key has nothing to
//! loosen here, and a port another holds is refused at once (`ERROR_ACCESS_DENIED`).
//!
//! The port is opened for overlapped calls and never waits beyond what a call is asked to: its
//! read timeouts make a read return what is queued at once, a write waits at most
//! [`WRITE_WAIT_MS`] for the driver to take its bytes, and a wait for input is the port's
//! character event under the caller's bound. An overlapped call still pending when its bound is
//! reached is cancelled and waited for before its call returns, so no call leaves the system a
//! buffer or an `OVERLAPPED` of its frame. Nothing here allocates: the line is three handles.

use core::ffi::c_int;
use core::ptr;

use windows_sys::Win32::Devices::Communication as comm;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_IO_PENDING, ERROR_TOO_MANY_OPEN_FILES, GENERIC_READ,
    GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, OPEN_EXISTING,
};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

use wz_runtime_coop::serial_link::{SerialDevice, SerialOpen};
use wz_runtime_coop::session_drive::{SerialLocator, SERIAL_PATH_LEN};
use wz_runtime_coop::ClockSource;
use wz_session_core::link::{LinkCause, LostCause};
use wz_session_core::locator_grammar::SerialAddress;
use wz_session_core::transport_refusal::LinkOpenError;

/// The longest a write waits for the driver to take its bytes, in milliseconds: a port whose
/// output queue is full takes what it has room for within this and the write answers how much.
pub const WRITE_WAIT_MS: u32 = 1;

/// Why a serial line could not be opened or used, each with the system's error where it has one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsSerialError {
    /// The locator names a pin pair, which no COM port is.
    Pins,
    /// The name is empty, longer than a locator holds, or holds a NUL.
    Path,
    /// The baud rate has no speed in the table zenoh-pico's POSIX tty takes.
    Rate(u32),
    /// `CreateFileW` failed with this error: `ERROR_FILE_NOT_FOUND` for no such port,
    /// `ERROR_ACCESS_DENIED` for one another opener holds.
    Open(u32),
    /// The name opens, and is no communications device (`GetCommState` refused it).
    NotACommPort,
    /// Setting the port's state, timeouts or event mask failed with this error.
    Settings(u32),
    /// `PurgeComm` failed with this error.
    Purge(u32),
    /// A write failed with this error.
    Write(u32),
    /// A read failed with this error.
    Read(u32),
    /// The system had no event object to give the line.
    Event(u32),
}

impl WindowsSerialError {
    /// The system's error of the call that failed; none for a port the endpoint names wrongly,
    /// which no number tells.
    const fn code(self) -> Option<i32> {
        match self {
            Self::Open(code)
            | Self::Settings(code)
            | Self::Purge(code)
            | Self::Write(code)
            | Self::Read(code)
            | Self::Event(code) => Some(code.cast_signed()),
            Self::Pins | Self::Path | Self::Rate(_) | Self::NotACommPort => None,
        }
    }
}

/// The speed table zenoh-pico's POSIX tty reads a rate with
/// (`vendor/zenoh-pico/src/link/transport/serial/tty_posix.c` @ `_z_posix_tty_baudrate_to_speed`):
/// a COM port takes any rate, and is held to the same table so a locator opens a line on Windows
/// exactly where it opens one on Linux.
fn rate_in_table(baudrate: u32) -> bool {
    matches!(
        baudrate,
        1200 | 2400 | 4800 | 9600 | 19200 | 38400 | 57600 | 115200 | 230400
    )
}

/// The device prefix a COM port's name is opened under.
const DEVICE_PREFIX: &str = "\\\\.\\";

/// The UTF-16 units of the longest name a line opens: the prefix, the path and its NUL.
const NAME_UNITS: usize = DEVICE_PREFIX.len() + SERIAL_PATH_LEN + 1;

/// `path` as `CreateFileW` takes it: under [`DEVICE_PREFIX`] unless it is there already, in
/// UTF-16, NUL terminated; `None` for an empty path, one longer than a locator holds, or one with
/// a NUL.
fn device_name(path: &str) -> Option<[u16; NAME_UNITS]> {
    if path.is_empty() || path.len() > SERIAL_PATH_LEN || path.contains('\0') {
        return None;
    }
    let prefix = if path.starts_with(DEVICE_PREFIX) {
        ""
    } else {
        DEVICE_PREFIX
    };
    let mut name = [0u16; NAME_UNITS];
    // A UTF-16 text has no more units than its UTF-8 bytes, so the path and the prefix fit in
    // front of the NUL the array ends with.
    for (slot, unit) in name
        .iter_mut()
        .zip(prefix.encode_utf16().chain(path.encode_utf16()))
    {
        *slot = unit;
    }
    Some(name)
}

/// The DCB's flag word for a binary line with no flow control, DTR and RTS raised as a POSIX tty
/// raises them when it is opened: `fBinary` (bit 0), `fDtrControl` `DTR_CONTROL_ENABLE` (bits
/// 4-5) and `fRtsControl` `RTS_CONTROL_ENABLE` (bits 12-13); parity checking, CTS and DSR flow
/// control, XON/XOFF, NUL stripping and abort-on-error all off.
const DCB_FLAGS: u32 = 1 | (1 << 4) | (1 << 12);

/// An event object the line's overlapped calls complete into: manual-reset, as an `OVERLAPPED`
/// event must be when the same call is waited for by `GetOverlappedResult`.
struct Event(HANDLE);

impl Event {
    fn new() -> Result<Self, WindowsSerialError> {
        // SAFETY: no attributes and no name; the call makes a handle or fails.
        let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if event.is_null() {
            // SAFETY: plain call.
            return Err(WindowsSerialError::Event(unsafe { GetLastError() }));
        }
        Ok(Self(event))
    }

    /// An `OVERLAPPED` that completes into this event.
    fn overlapped(&self) -> OVERLAPPED {
        OVERLAPPED {
            hEvent: self.0,
            ..OVERLAPPED::default()
        }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the event's own handle, closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// One open COM port on the host.
pub struct WindowsSerialLine {
    port: HANDLE,
    /// What a read completes into.
    read: Event,
    /// What a write completes into.
    written: Event,
    /// What a wait for input completes into.
    input: Event,
}

impl WindowsSerialLine {
    /// Open the COM port at `path` at `baudrate` and set it as zenoh-pico sets a tty (see the
    /// module). The port is held by this opener alone whatever `exclusive` asks (see the
    /// module), so the argument is the locator's and changes nothing here.
    pub fn open(path: &str, baudrate: u32, exclusive: bool) -> Result<Self, WindowsSerialError> {
        let _ = exclusive;
        if !rate_in_table(baudrate) {
            return Err(WindowsSerialError::Rate(baudrate));
        }
        let name = device_name(path).ok_or(WindowsSerialError::Path)?;
        let (read, written, input) = (Event::new()?, Event::new()?, Event::new()?);
        // SAFETY: `name` is a live NUL-terminated UTF-16 string; no sharing, no attributes and no
        // template.
        let port = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                ptr::null_mut(),
            )
        };
        if port == INVALID_HANDLE_VALUE {
            // SAFETY: plain call.
            return Err(WindowsSerialError::Open(unsafe { GetLastError() }));
        }
        // Owned from here, so an early return closes it.
        let line = Self {
            port,
            read,
            written,
            input,
        };
        line.set_line(baudrate)?;
        line.discard_queued()?;
        Ok(line)
    }

    /// Set the port binary at `baudrate`, eight data bits, no parity, one stop bit, no flow
    /// control; reads that return what is queued at once, writes bounded by [`WRITE_WAIT_MS`],
    /// and the character event a wait for input waits on.
    fn set_line(&self, baudrate: u32) -> Result<(), WindowsSerialError> {
        let mut dcb = comm::DCB {
            DCBlength: core::mem::size_of::<comm::DCB>() as u32,
            ..comm::DCB::default()
        };
        // SAFETY: the port's own handle and a live DCB of the length it states.
        if unsafe { comm::GetCommState(self.port, &mut dcb) } == 0 {
            return Err(WindowsSerialError::NotACommPort);
        }
        dcb.BaudRate = baudrate;
        dcb._bitfield = DCB_FLAGS;
        dcb.ByteSize = 8;
        dcb.Parity = comm::NOPARITY;
        dcb.StopBits = comm::ONESTOPBIT;
        // A read returns at once with what is queued, nothing included (the interval at its
        // largest and both totals zero); a write waits for the driver within its bound.
        let timeouts = comm::COMMTIMEOUTS {
            ReadIntervalTimeout: u32::MAX,
            ReadTotalTimeoutMultiplier: 0,
            ReadTotalTimeoutConstant: 0,
            WriteTotalTimeoutMultiplier: 0,
            WriteTotalTimeoutConstant: WRITE_WAIT_MS,
        };
        // SAFETY: the port's own handle and live structures.
        let set = unsafe {
            comm::SetCommState(self.port, &dcb) != 0
                && comm::SetCommTimeouts(self.port, &timeouts) != 0
                && comm::SetCommMask(self.port, comm::EV_RXCHAR) != 0
        };
        if !set {
            // SAFETY: plain call.
            return Err(WindowsSerialError::Settings(unsafe { GetLastError() }));
        }
        Ok(())
    }

    /// How many bytes the port's input queue holds, `None` when the port cannot tell.
    fn queued(&self) -> Option<u32> {
        let mut errors = 0;
        let mut status = comm::COMSTAT::default();
        // SAFETY: the port's own handle and live outputs.
        (unsafe { comm::ClearCommError(self.port, &mut errors, &mut status) } != 0)
            .then_some(status.cbInQue)
    }

    /// Finish the overlapped call `overlapped` names: the bytes it moved, waiting for it when
    /// `wait` and cancelling it otherwise, so it never outlives the frame that holds it. The error
    /// of a call that failed or was cancelled.
    fn finish(&self, overlapped: &OVERLAPPED, wait: bool) -> Result<u32, u32> {
        if !wait {
            // SAFETY: the port's own handle and the call's own `OVERLAPPED`, still live. A call
            // that completed first is not cancelled, and is read below as completed.
            unsafe { CancelIoEx(self.port, overlapped) };
        }
        let mut moved = 0;
        // SAFETY: as above; the wait returns once the call has completed or been cancelled.
        if unsafe { GetOverlappedResult(self.port, overlapped, &mut moved, 1) } != 0 {
            Ok(moved)
        } else {
            // SAFETY: plain call.
            Err(unsafe { GetLastError() })
        }
    }
}

impl SerialDevice for WindowsSerialLine {
    type Error = WindowsSerialError;

    fn lost_cause_of(error: &WindowsSerialError) -> LostCause {
        LostCause::OsError(error.code().unwrap_or(0))
    }

    // One overlapped write, waited for within the port's write timeout: what the driver took.
    fn write(&self, bytes: &[u8]) -> Result<usize, WindowsSerialError> {
        let length = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
        let mut overlapped = self.written.overlapped();
        // SAFETY: `bytes` is live and readable for `length`, and `overlapped` lives until the call
        // has finished (`finish` waits for it).
        let started = unsafe {
            WriteFile(
                self.port,
                bytes.as_ptr(),
                length,
                ptr::null_mut(),
                &mut overlapped,
            )
        };
        // SAFETY: plain call.
        if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
            // SAFETY: plain call.
            return Err(WindowsSerialError::Write(unsafe { GetLastError() }));
        }
        self.finish(&overlapped, true)
            .map(|taken| taken as usize)
            .map_err(WindowsSerialError::Write)
    }

    // The port's character event, after a look at the input queue: an event raised before the
    // wait began is not raised again for bytes still queued.
    fn wait_readable(&self, timeout_ms: c_int) {
        if self.queued().is_some_and(|queued| queued > 0) {
            return;
        }
        let mut overlapped = self.input.overlapped();
        let mut events = 0;
        // SAFETY: `events` and `overlapped` live until the call has finished (`finish` below).
        let started = unsafe { comm::WaitCommEvent(self.port, &mut events, &mut overlapped) };
        // SAFETY: plain call.
        if started != 0 || unsafe { GetLastError() } != ERROR_IO_PENDING {
            // Completed at once, or failed: the read that follows reads or reports it.
            return;
        }
        let bound = u32::try_from(timeout_ms).unwrap_or(INFINITE);
        // SAFETY: the event this call completes into, live.
        let completed = unsafe { WaitForSingleObject(self.input.0, bound) } == WAIT_OBJECT_0;
        // A wait that ended unanswered is cancelled, and waited for, before `overlapped` goes.
        let _ = self.finish(&overlapped, completed);
    }

    fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, WindowsSerialError> {
        let length = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        let mut overlapped = self.read.overlapped();
        // SAFETY: `buf` is live and writable for `length`, and `overlapped` lives until the call
        // has finished (`finish` waits for it); the port's read timeouts complete it at once.
        let started = unsafe {
            ReadFile(
                self.port,
                buf.as_mut_ptr(),
                length,
                ptr::null_mut(),
                &mut overlapped,
            )
        };
        // SAFETY: plain call.
        if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
            // SAFETY: plain call.
            return Err(WindowsSerialError::Read(unsafe { GetLastError() }));
        }
        // A COM port has no end of stream to report: nothing read is nothing queued.
        match self.finish(&overlapped, true) {
            Ok(0) => Ok(None),
            Ok(got) => Ok(Some(got as usize)),
            Err(error) => Err(WindowsSerialError::Read(error)),
        }
    }

    fn discard_queued(&self) -> Result<(), WindowsSerialError> {
        let flags =
            comm::PURGE_RXABORT | comm::PURGE_RXCLEAR | comm::PURGE_TXABORT | comm::PURGE_TXCLEAR;
        // SAFETY: the port's own handle.
        if unsafe { comm::PurgeComm(self.port, flags) } == 0 {
            // SAFETY: plain call.
            return Err(WindowsSerialError::Purge(unsafe { GetLastError() }));
        }
        Ok(())
    }

    // No handle another thread could wait on for a COM port's input: its character event is an
    // overlapped call's, which this line's own wait makes and ends. A link over the line waits in
    // its own loop (`SerialDevice::input_wait`).
}

// SAFETY: the line's handles are the process's, valid on any thread, and its calls keep no state
// between them in the value: each overlapped call lives in its own frame and is finished before it
// returns. Two threads' calls of one kind would share that kind's event, which the link never
// makes: one thread drives a line (`SerialDevice`).
unsafe impl Send for WindowsSerialLine {}
// SAFETY: as above.
unsafe impl Sync for WindowsSerialLine {}

impl Drop for WindowsSerialLine {
    fn drop(&mut self) {
        // SAFETY: the port's own handle, closed once; no call of the line is pending, as each
        // finishes before it returns.
        unsafe { CloseHandle(self.port) };
    }
}

/// The host's COM ports as a stack's serial lines.
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsSerialOpen;

/// A failed open of a COM port as the stack's refusal of the link: what the locator names wrongly
/// for a host is permanent, a port absent or held by another may answer later, and anything else
/// is worth a later try. The system's number is told beside it, as a tty's is on a POSIX host.
fn open_refused(error: WindowsSerialError) -> LinkOpenError {
    match error {
        WindowsSerialError::Pins
        | WindowsSerialError::Path
        | WindowsSerialError::Rate(_)
        | WindowsSerialError::NotACommPort => LinkOpenError::Unsupported,
        WindowsSerialError::Open(ERROR_TOO_MANY_OPEN_FILES) | WindowsSerialError::Event(_) => {
            LinkOpenError::Exhausted
        }
        _ => LinkOpenError::Refused,
    }
    .told_by(|| {
        error
            .code()
            .map_or(LinkCause::UNSTATED, LinkCause::of_os_error)
    })
}

impl SerialOpen for WindowsSerialOpen {
    type Device = WindowsSerialLine;

    fn open(&self, at: &SerialLocator) -> Result<WindowsSerialLine, LinkOpenError> {
        let path = match at.address() {
            SerialAddress::Device(path) => path,
            SerialAddress::Pins { .. } => return Err(open_refused(WindowsSerialError::Pins)),
        };
        WindowsSerialLine::open(path, at.baudrate, at.options.exclusive).map_err(open_refused)
    }

    fn now_us(&self) -> u64 {
        super::WindowsClock.now_us()
    }
}

wz_runtime_coop::with_heap_link_seams! {
    /// The links of a stack `S` with links over the host's COM ports beside them: what a
    /// cooperative engine on this host dials and listens on `serial/` locators with
    /// (`WindowsSerialLinks::<S>::new(links, WindowsSerialOpen)`).
    pub type WindowsSerialLinks<S, N = wz_runtime_coop::link_cells::OneTask> =
        wz_runtime_coop::serial_link::SerialLinks<S, WindowsSerialOpen, N>;

    /// The line a `serial/` link of [`WindowsSerialLinks`] holds, which the stack `S` it wraps
    /// places as one of its own links.
    pub type WindowsSerialStream<N = wz_runtime_coop::link_cells::OneTask> =
        wz_runtime_coop::serial_link::LineLease<
            WindowsSerialLine,
            <N as wz_runtime_coop::link_cells::CountKind>::Shared,
        >;
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND};
    use wz_runtime_coop::locator_text::parse_locator;

    /// A bound for a wait whose test says what ends it: an hour.
    const HOUR_MS: i32 = 3_600_000;

    /// What the stack's open answers for `text`, a serial locator.
    fn open(text: &str) -> Result<(), LinkOpenError> {
        let at = parse_locator(text)
            .ok()
            .and_then(|locator| locator.as_serial())
            .expect("a serial locator");
        WindowsSerialOpen.open(&at).map(|_| ())
    }

    /// A port's name is opened under the device prefix, once: a bare name gains it, a name that
    /// has it keeps it, and a name no locator holds is refused. Turned red by a prefix added twice
    /// or not at all.
    #[test]
    fn a_port_name_is_opened_under_the_device_prefix_once() {
        let text = |path: &str| {
            let name = device_name(path).expect("a name");
            let end = name.iter().position(|&unit| unit == 0).expect("a NUL");
            std::string::String::from_utf16(&name[..end]).expect("UTF-16")
        };
        assert_eq!(text("COM3"), "\\\\.\\COM3");
        assert_eq!(text("\\\\.\\COM10"), "\\\\.\\COM10");
        assert!(device_name("").is_none());
        assert!(device_name("COM\x001").is_none());
        assert!(device_name(&"C".repeat(SERIAL_PATH_LEN + 1)).is_none());
    }

    /// A port that failed is lost for the system's error of the call, and one named wrongly for no
    /// number. Turned red by a failed read or write told with none.
    #[test]
    fn a_port_is_lost_for_the_error_of_its_call() {
        let lost = |error| WindowsSerialLine::lost_cause_of(&error);
        let denied = LostCause::OsError(ERROR_ACCESS_DENIED.cast_signed());
        assert_eq!(lost(WindowsSerialError::Read(ERROR_ACCESS_DENIED)), denied);
        assert_eq!(lost(WindowsSerialError::Write(ERROR_ACCESS_DENIED)), denied);
        assert_eq!(
            lost(WindowsSerialError::NotACommPort),
            LostCause::OsError(0)
        );
    }

    /// What a port cannot be opened from is refused with its reason, and the stack's open reads
    /// each as permanent or worth a later try: a rate out of the table, a pin pair and a device
    /// that is no COM port are permanent, a port that is not there may be plugged in. Turned red
    /// by a refusal mapped to the other kind, or a pin pair or an unknown rate taken.
    #[test]
    fn a_port_that_cannot_be_opened_is_refused_with_its_reason() {
        assert_eq!(
            WindowsSerialLine::open("COM1", 12_345, true).err(),
            Some(WindowsSerialError::Rate(12_345))
        );
        assert_eq!(
            WindowsSerialLine::open("NUL", 9_600, true).err(),
            Some(WindowsSerialError::NotACommPort)
        );
        assert_eq!(
            WindowsSerialLine::open("COM250", 9_600, true).err(),
            Some(WindowsSerialError::Open(ERROR_FILE_NOT_FOUND))
        );
        assert_eq!(
            open("serial/3.4#baudrate=9600"),
            Err(LinkOpenError::Unsupported)
        );
        assert_eq!(
            open("serial/NUL#baudrate=9600"),
            Err(LinkOpenError::Unsupported)
        );
        assert_eq!(
            open("serial/COM250#baudrate=9600"),
            Err(LinkOpenError::Refused
                .told_by(|| LinkCause::of_os_error(ERROR_FILE_NOT_FOUND.cast_signed())))
        );
    }

    /// Over the two ends of a null-modem pair, named by `WZ_SERIAL_PAIR` as `<one>,<other>`
    /// (com0com's default pair is `CNCA0,CNCB0`), bytes go both ways, a read with nothing queued
    /// answers at once, a wait for input ends when bytes arrive and within its bound when none do,
    /// a discard drops what was queued, and a second opener of a held end is refused as worth a
    /// later try. Run only when asked (`--ignored`) on a host that has the pair; asked without
    /// one it fails by name, never passes. Turned red by a blocking read, a write that loses
    /// bytes, a wait that misses queued input, or a discard that drops nothing.
    #[test]
    #[ignore = "needs a null-modem pair named by WZ_SERIAL_PAIR"]
    fn a_null_modem_pair_carries_bytes_both_ways() {
        let pair = std::env::var("WZ_SERIAL_PAIR").unwrap_or_default();
        let Some((first, second)) = pair.split_once(',') else {
            panic!("NEEDS WZ_SERIAL_PAIR naming a null-modem pair as <one>,<other>, read {pair:?}");
        };
        let held = |name: &str| {
            WindowsSerialLine::open(name, 115_200, true).unwrap_or_else(|error| {
                panic!("NEEDS the null-modem pair {pair} on this host: {name} gave {error:?}")
            })
        };
        let (a, b) = (held(first), held(second));
        let mut buf = [0u8; 16];
        assert_eq!(a.try_read(&mut buf), Ok(None), "nothing queued");
        // A quiet wait ends: nothing is sent before it returns.
        a.wait_readable(50);
        assert_eq!(b.write(b"\x00zenoh\x00"), Ok(7));
        // Each wait below ends at bytes the other end wrote before it.
        let mut got = std::vec::Vec::new();
        while got.len() < 7 {
            a.wait_readable(HOUR_MS);
            if let Some(n) = a.try_read(&mut buf).expect("a sound line") {
                got.extend_from_slice(&buf[..n]);
            }
        }
        assert_eq!(got, b"\x00zenoh\x00");
        assert_eq!(a.write(b"back"), Ok(4));
        b.wait_readable(HOUR_MS);
        assert_eq!(b.try_read(&mut buf), Ok(Some(4)));
        assert_eq!(&buf[..4], b"back");
        assert_eq!(b.write(b"stale"), Ok(5));
        a.wait_readable(HOUR_MS);
        a.discard_queued().expect("a purge");
        assert_eq!(a.try_read(&mut buf), Ok(None), "the stale bytes are gone");
        assert_eq!(
            WindowsSerialLine::open(first, 9_600, false).err(),
            Some(WindowsSerialError::Open(ERROR_ACCESS_DENIED)),
            "an end another holds"
        );
        assert_eq!(
            open(&std::format!("serial/{first}#baudrate=9600")),
            Err(LinkOpenError::Refused
                .told_by(|| LinkCause::of_os_error(ERROR_ACCESS_DENIED.cast_signed())))
        );
    }
}
