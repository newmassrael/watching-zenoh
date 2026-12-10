// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! One session in two groups of the host's loopback interface: the group its listen key names and
//! a row `zext_config_group` adds beside it. Two other sessions are each in one of the groups. The
//! session in both hears each of the others and each hears it; the two others share no group, so
//! neither hears the other, as zenoh-pico's peer forwards nothing between its transports. Driven
//! through the exported `z_*` symbols, as a C program drives them. The groups are real ones on
//! the loopback interface, so the test needs a multicast route on the host, as every group test of
//! the host's sockets does.

#![cfg(all(feature = "session-groups", feature = "peer", target_os = "linux"))]

use std::ffi::{c_void, CStr, CString};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_pico::session_groups::zext_config_group;
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_bytes_to_slice, z_close, z_closure_sample,
    z_closure_sample_move, z_config_default, z_config_loan_mut, z_config_move,
    z_declare_subscriber, z_loaned_sample_t, z_open, z_owned_config_t, z_owned_session_t,
    z_owned_slice_t, z_owned_subscriber_t, z_put, z_sample_payload, z_session_drop, z_session_loan,
    z_session_loan_mut, z_session_move, z_slice_data, z_slice_drop, z_slice_len, z_slice_loan,
    z_slice_move, z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert, Z_CONFIG_LISTEN_KEY,
    Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::free_port;

/// How long the members are given to hear each other: a member's puts reach another once that
/// one has taken its Join, which pico's preset sends every 2.5 s, so several intervals with room.
const HEARD_WITHIN: Duration = Duration::from_secs(30);

/// How long the two that share no group keep putting after the others have heard each other.
const UNHEARD_FOR: Duration = Duration::from_secs(3);

/// What every member subscribes to.
const EVERY_KEY: &CStr = c"demo/session-groups/**";

/// The payloads heard by one member's subscriber, shared with its callback.
type Heard = Mutex<Vec<Vec<u8>>>;

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let heard = &*(context as *const Heard);
    let mut slice: z_owned_slice_t = std::mem::zeroed();
    if z_bytes_to_slice(z_sample_payload(sample), &mut slice) == Z_OK {
        let loaned = z_slice_loan(&slice);
        let (data, len) = (z_slice_data(loaned), z_slice_len(loaned));
        if !data.is_null() {
            if let Ok(mut heard) = heard.lock() {
                heard.push(std::slice::from_raw_parts(data, len).to_vec());
            }
        }
        z_slice_drop(z_slice_move(&mut slice));
    }
}

unsafe extern "C" fn on_drop(context: *mut c_void) {
    drop(Arc::from_raw(context as *const Heard));
}

/// A group of this host's loopback interface, `n` its own address, on a port no other test is on.
fn loopback_group(n: u8) -> CString {
    CString::new(format!("udp/224.0.0.{n}:{}#iface=lo", free_port())).unwrap()
}

/// One peer session: its subscriber to [`EVERY_KEY`], what it heard there, and the key and payload
/// it puts.
struct Member {
    session: z_owned_session_t,
    subscriber: z_owned_subscriber_t,
    heard: Arc<Heard>,
    key: &'static CStr,
    says: &'static CStr,
}

impl Member {
    /// Open a peer session in the group `listen` names and the group of `row`, if any, and
    /// subscribe it to [`EVERY_KEY`].
    unsafe fn open(
        listen: &CStr,
        row: Option<&CStr>,
        key: &'static CStr,
        says: &'static CStr,
    ) -> Self {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        let loaned = z_config_loan_mut(&mut cfg);
        assert_eq!(
            zp_config_insert(loaned, Z_CONFIG_MODE_KEY, c"peer".as_ptr()),
            Z_OK
        );
        assert_eq!(
            zp_config_insert(loaned, Z_CONFIG_LISTEN_KEY, listen.as_ptr()),
            Z_OK
        );
        if let Some(row) = row {
            assert_eq!(
                zext_config_group(loaned, std::ptr::null(), row.as_ptr(), std::ptr::null()),
                Z_OK
            );
        }
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK,
            "the session of {listen:?} and {row:?} did not open"
        );
        let heard = Arc::new(Heard::default());
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                Some(on_sample),
                Some(on_drop),
                Arc::into_raw(Arc::clone(&heard)) as *mut c_void,
            ),
            Z_OK
        );
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, EVERY_KEY.as_ptr()), Z_OK);
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&session),
                &mut subscriber,
                z_view_keyexpr_loan(&view),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        Self {
            session,
            subscriber,
            heard,
            key,
            says,
        }
    }

    /// Put this member's payload on its key.
    unsafe fn put(&self) {
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, self.key.as_ptr()), Z_OK);
        let mut payload = std::mem::zeroed();
        assert_eq!(
            z_bytes_copy_from_str(&mut payload, self.says.as_ptr()),
            Z_OK
        );
        assert_eq!(
            z_put(
                z_session_loan(&self.session),
                z_view_keyexpr_loan(&view),
                z_bytes_move(&mut payload),
                std::ptr::null(),
            ),
            Z_OK,
            "a put of {:?}",
            self.says
        );
    }

    /// Whether this member's subscriber heard what `speaker` says.
    fn has_heard(&self, speaker: &Member) -> bool {
        self.heard
            .lock()
            .unwrap()
            .iter()
            .any(|heard| heard.as_slice() == speaker.says.to_bytes())
    }

    /// Undeclare the subscriber and close the session.
    unsafe fn close(mut self) {
        assert_eq!(
            z_undeclare_subscriber(z_subscriber_move(&mut self.subscriber)),
            Z_OK
        );
        z_close(z_session_loan_mut(&mut self.session), std::ptr::null());
        z_session_drop(z_session_move(&mut self.session));
    }
}

/// The session in both groups hears each of the two others and each of them hears it, while the
/// two others, each in one group, never hear each other. Turned red by an open that joins only
/// the key's group (the second group's member and the session in both never hear each other), or
/// by a session that hands what one group carried to the other.
#[test]
#[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
fn a_session_in_two_groups_hears_each_and_the_groups_stay_apart() {
    let _program = crate::programs::admit();
    let (first, second) = (loopback_group(224), loopback_group(225));
    unsafe {
        let both = Member::open(
            &first,
            Some(&second),
            c"demo/session-groups/both",
            c"from-the-session-in-both",
        );
        let in_first = Member::open(
            &first,
            None,
            c"demo/session-groups/first",
            c"from-the-first-group",
        );
        let in_second = Member::open(
            &second,
            None,
            c"demo/session-groups/second",
            c"from-the-second-group",
        );
        let heard_pairs = [
            (&both, &in_first),
            (&both, &in_second),
            (&in_first, &both),
            (&in_second, &both),
        ];
        let deadline = Instant::now() + HEARD_WITHIN;
        loop {
            let missing: Vec<_> = heard_pairs
                .iter()
                .filter(|(listener, speaker)| !listener.has_heard(speaker))
                .map(|(listener, speaker)| (listener.says, speaker.says))
                .collect();
            if missing.is_empty() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "within {HEARD_WITHIN:?}, these (listener, speaker) did not hear each other: \
                 {missing:?}"
            );
            for member in [&both, &in_first, &in_second] {
                member.put();
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let quiet_until = Instant::now() + UNHEARD_FOR;
        while Instant::now() < quiet_until {
            in_first.put();
            in_second.put();
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(
            !in_second.has_heard(&in_first),
            "the second group's member heard the first group's"
        );
        assert!(
            !in_first.has_heard(&in_second),
            "the first group's member heard the second group's"
        );
        in_second.close();
        in_first.close();
        both.close();
    }
}
