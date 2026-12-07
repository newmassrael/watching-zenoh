// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The readiness set of this platform's sockets (`LinkWaits::ready_set`): the links one thread of
//! a session's read team owns, each by the event object its socket's readiness sets
//! (`SocketEvent`, named by its link as `WaitOn::Event`), held in the set from the moment the
//! thread takes the link until it lets go of it, beside an event of the set's own that its wake
//! sets. One `WSAWaitForMultipleEvents` waits on them all, the wake first; the events found set
//! after it are read without waiting. A socket's event stays set while its input is unread, as
//! the session's other waits read it (`SocketEvent::before_read`), so a link whose input stays
//! unread is answered again. The system asks for the events named to each wait, so a hold or a
//! let-go made while the owner waits wakes that wait, and the next names the set as it is now.
//! A socket's event is raised for whatever its association asks; a set asks nothing more of it, so
//! a hold for room waits on the event as a gathered wait does (`WindowsWaits::wait_ready`).

wz_runtime_coop::with_heap_link_seams! {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Networking::WinSock as winsock;
    use wz_runtime_coop::session_drive::{ReadySet, SessionWake, WaitOn};

    use super::EventWake;

    /// The most links one set holds: one wait takes at most the system's count of events, and
    /// the set's wake takes one of them.
    const SET_LINKS: usize = winsock::WSA_MAXIMUM_WAIT_EVENTS as usize - 1;

    /// The links a set holds: each one's event and the key it was held under, the first `len`.
    struct Held {
        events: [usize; SET_LINKS],
        keys: [usize; SET_LINKS],
        len: usize,
    }

    impl Held {
        /// Where the set holds `event`, among its first `len`.
        fn place(&self, event: usize) -> Option<usize> {
            self.events.get(..self.len)?.iter().position(|held| *held == event)
        }
    }

    /// A readiness set of event objects: its wake and the links held.
    pub(crate) struct EventSet {
        wake: EventWake,
        held: wz_host_sync::Mutex<Held>,
    }

    impl EventSet {
        /// A set holding no link; `None` where the system made no event for its wake.
        pub(crate) fn made() -> Option<Self> {
            Some(Self {
                wake: EventWake::made()?,
                held: wz_host_sync::Mutex::new(Held {
                    events: [0; SET_LINKS],
                    keys: [0; SET_LINKS],
                    len: 0,
                }),
            })
        }
    }

    impl ReadySet for EventSet {
        fn hold(&self, on: WaitOn, key: usize, _room: bool) -> bool {
            // A socket whose event the system refused names the socket itself, which no event of
            // the set's can stand for.
            let WaitOn::Event(event) = on else {
                return false;
            };
            {
                let mut held = self.held.lock();
                match held.place(event) {
                    Some(at) => {
                        if let Some(was) = held.keys.get_mut(at) {
                            *was = key;
                        }
                    }
                    None => {
                        let at = held.len;
                        let Some(place) = held.events.get_mut(at) else {
                            return false;
                        };
                        *place = event;
                        if let Some(place) = held.keys.get_mut(at) {
                            *place = key;
                        }
                        held.len = at + 1;
                    }
                }
            }
            SessionWake::wake(&self.wake);
            true
        }

        fn let_go(&self, on: WaitOn) {
            let WaitOn::Event(event) = on else {
                return;
            };
            {
                let mut held = self.held.lock();
                let Some(at) = held.place(event) else {
                    return;
                };
                let last = held.len - 1;
                held.events.swap(at, last);
                held.keys.swap(at, last);
                held.len = last;
            }
            SessionWake::wake(&self.wake);
        }

        fn wake(&self) {
            SessionWake::wake(&self.wake);
        }

        fn wait(&self, keys: &mut [usize], timeout_ms: u32) -> usize {
            let mut named: [HANDLE; SET_LINKS + 1] = [core::ptr::null_mut(); SET_LINKS + 1];
            let mut named_keys = [0usize; SET_LINKS];
            named[0] = self.wake.0 as HANDLE;
            let count = {
                let held = self.held.lock();
                for ((place, key), (event, held_key)) in named
                    .iter_mut()
                    .skip(1)
                    .zip(named_keys.iter_mut())
                    .zip(held.events.iter().zip(held.keys.iter()).take(held.len))
                {
                    *place = *event as HANDLE;
                    *key = *held_key;
                }
                held.len
            };
            let named = named.get(..=count).unwrap_or_default();
            // Below the system's "for ever".
            let timeout_ms = timeout_ms.min(i32::MAX.unsigned_abs());
            let mut first = 0;
            let mut wait_ms = timeout_ms;
            let mut found = 0;
            loop {
                let Some(rest) = named.get(first..).filter(|rest| !rest.is_empty()) else {
                    break;
                };
                // SAFETY: the events the set holds and its wake, each live while the set holds it
                // (a link's event is closed only with its socket, which its owner lets go of from
                // the set first), distinct, at most the system's count; the wait is not alertable.
                let got = unsafe {
                    winsock::WSAWaitForMultipleEvents(rest.len() as u32, rest.as_ptr(), 0, wait_ms, 0)
                };
                let at = got.wrapping_sub(winsock::WSA_WAIT_EVENT_0.unsigned_abs()) as usize;
                // A failure or a timeout answers past the events named.
                if at >= rest.len() {
                    break;
                }
                let at = first + at;
                if at == 0 {
                    // SAFETY: the set's own wake, live while the set is.
                    unsafe { winsock::WSAResetEvent(self.wake.0) };
                } else if let (Some(slot), Some(key)) = (keys.get_mut(found), named_keys.get(at - 1)) {
                    *slot = *key;
                    found += 1;
                }
                if found == keys.len() {
                    break;
                }
                // The events past the one found are looked at, not waited on.
                first = at + 1;
                wait_ms = 0;
            }
            found
        }
    }

    #[cfg(test)]
    mod tests {
        extern crate std;

        use std::time::{Duration, Instant};

        use windows_sys::Win32::Networking::WinSock as winsock;
        use wz_runtime_coop::session_drive::{ReadySet, WaitOn};

        use super::EventSet;

        /// An event of the test's, closed by the drop.
        struct Event(winsock::WSAEVENT);

        impl Event {
            fn made() -> Self {
                // SAFETY: no argument; a manual-reset event, not set.
                Self(unsafe { winsock::WSACreateEvent() })
            }

            fn on(&self) -> WaitOn {
                WaitOn::Event(self.0 as usize)
            }

            fn set(&self, set: bool) {
                // SAFETY: the test's own live event.
                unsafe {
                    if set {
                        winsock::WSASetEvent(self.0);
                    } else {
                        winsock::WSAResetEvent(self.0);
                    }
                }
            }
        }

        impl Drop for Event {
            fn drop(&mut self) {
                // SAFETY: the test's own event, closed once.
                unsafe { winsock::WSACloseEvent(self.0) };
            }
        }

        /// The events held and set are answered by their keys, every one set and only those, and
        /// again while they stay set; one let go of is not. CONTROL: no event set, no key and the
        /// wait runs to its bound. Turned red by a wait that answers only the first event set, or
        /// one that names an event let go of.
        #[test]
        fn the_events_set_are_answered_by_their_keys() {
            let set = EventSet::made().expect("the system makes the wake");
            let events = [Event::made(), Event::made(), Event::made()];
            for (key, event) in (10..).zip(&events) {
                assert!(set.hold(event.on(), key, false));
            }
            // The holds woke the set: the wake is taken first.
            let mut keys = [0usize; 4];
            assert_eq!(set.wait(&mut keys, 0), 0, "the holds' wake");
            assert_eq!(set.wait(&mut keys, 20), 0, "CONTROL: none set");
            events[0].set(true);
            events[2].set(true);
            let found = set.wait(&mut keys, 1_000);
            let mut answered = keys[..found].to_vec();
            answered.sort_unstable();
            assert_eq!(answered, [10, 12], "both events set, by their keys");
            assert_eq!(set.wait(&mut keys, 1_000), 2, "still set");
            set.let_go(events[0].on());
            assert_eq!(set.wait(&mut keys, 0), 0, "the let-go's wake");
            assert_eq!(set.wait(&mut keys, 1_000), 1);
            assert_eq!(keys[0], 12, "the event let go of is not answered");
            events[2].set(false);
            assert_eq!(set.wait(&mut keys, 20), 0);
        }

        /// A wake from another thread ends a long wait, answering no key; a socket's own handle,
        /// which names no event, is refused. CONTROL: the refused hold wakes nothing. Turned red by a
        /// wait that leaves its wake out of the events it names.
        #[test]
        fn a_wake_ends_the_wait_and_a_socket_without_an_event_is_refused() {
            let set = std::sync::Arc::new(EventSet::made().expect("the system makes the wake"));
            assert!(!set.hold(WaitOn::Socket(4), 1, false), "no event to wait on");
            let mut keys = [0usize; 2];
            assert_eq!(set.wait(&mut keys, 20), 0, "CONTROL: nothing woke the set");
            let waker = set.clone();
            let woke = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                waker.wake();
            });
            let began = Instant::now();
            assert_eq!(set.wait(&mut keys, 60_000), 0);
            assert!(began.elapsed() < Duration::from_secs(5));
            woke.join().expect("the waker ends");
        }
    }
}
