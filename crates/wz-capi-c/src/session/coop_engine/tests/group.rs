// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! zenoh-ext's group membership through the `wz_capi_c_group_*` and `wz_capi_c_member_*` doors, on
//! sessions of this library that meet in the simulated world (`crate::sim_world`): who is in a view,
//! who leads it and what its listener is told are read once the world rests, and a lease runs out in
//! the world's time.
//!
//! A member that joins announces itself, so one that joined before it hears of it at once. One that
//! joins after another is told of it by the beacon the other publishes, whose record it then asks
//! for by a query: the two orders are two paths.

use super::pair::{across, alone, on_key};
#[cfg(feature = "router-node")]
use super::pair::{two_clients_of, SOUTH_OF_CLIENTS};
use super::*;
use std::ffi::c_void;
use std::sync::Mutex;

use crate::abi::z_view_string_t;
use crate::group::*;
use crate::result::{ZResult, WZ_CAPI_C_E_UNSUPPORTED, Z_EINVAL};
use crate::string::{z_string_data, z_string_len, z_view_string_loan};

const GROUP: &str = "wz/group";

/// The lease of every member, in milliseconds: its beacon comes each [`BEACON_MS`].
const LEASE_MS: u64 = 1_000;
const BEACON_MS: u64 = LEASE_MS / 2;

/// The text of a view a door filled in.
unsafe fn text_of(view: &z_view_string_t) -> String {
    // SAFETY: the view's text is the group's, which stands for the caller's call.
    unsafe {
        let loaned = z_view_string_loan(view);
        let bytes =
            std::slice::from_raw_parts(z_string_data(loaned).cast::<u8>(), z_string_len(loaned));
        String::from_utf8(bytes.to_vec()).unwrap()
    }
}

/// The id a door writes as a view.
fn id_by(door: impl FnOnce(*mut z_view_string_t) -> ZResult) -> String {
    // SAFETY: the view is a local the door fills in, and what it points at stands for this call.
    unsafe {
        let mut view: z_view_string_t = std::mem::zeroed();
        assert_eq!(door(&mut view), Z_OK);
        text_of(&view)
    }
}

/// A member `id`, or the code it is refused with.
fn member(
    id: &str,
    state: impl FnOnce(&mut wz_capi_c_member_options_t),
) -> Result<wz_capi_c_owned_member_t, ZResult> {
    on_key(id, |ke| {
        // SAFETY: the options and the member are locals; the id stands for the call, which copies it.
        unsafe {
            let mut options = wz_capi_c_member_options_t {
                lease_ms: LEASE_MS,
                refresh_ratio: BEACON_MS as f32 / LEASE_MS as f32,
                ..Default::default()
            };
            state(&mut options);
            let mut member: wz_capi_c_owned_member_t = std::mem::zeroed();
            match wz_capi_c_member_new(&mut member, ke, &mut options) {
                Z_OK => Ok(member),
                refused => {
                    assert!(!wz_capi_c_internal_member_check(&member), "a gravestone");
                    Err(refused)
                }
            }
        }
    })
}

/// What a group's listener was told, each event as `kind id`, a join with the lease its record
/// states.
type Told = Mutex<Vec<String>>;

unsafe extern "C" fn tell(event: *const wz_capi_c_loaned_group_event_t, context: *mut c_void) {
    // SAFETY: the context is a leaked `Told` of the test's; the event is the door's, live for the
    // call, and so is what it lends.
    let (kind, id, lease, told) = unsafe {
        let kind = match wz_capi_c_group_event_get_kind(event) {
            WZ_CAPI_C_GROUP_EVENT_KIND_JOIN => "join",
            WZ_CAPI_C_GROUP_EVENT_KIND_LEAVE => "leave",
            WZ_CAPI_C_GROUP_EVENT_KIND_LEASE_EXPIRED => "expired",
            _ => "leader",
        };
        let id = id_by(|view| wz_capi_c_group_event_get_member_id(event, view));
        let member = wz_capi_c_group_event_get_member(event);
        let lease = (!member.is_null()).then(|| wz_capi_c_member_get_lease_ms(member));
        (kind, id, lease, &*context.cast::<Told>())
    };
    let lease = lease.map_or(String::new(), |lease| format!(" for {lease}"));
    told.lock().unwrap().push(format!("{kind} {id}{lease}"));
}

/// A session's group, and what its listener was told from the join on.
struct Joined {
    group: wz_capi_c_owned_group_t,
    told: &'static Told,
}

impl Joined {
    /// `id` joins [`GROUP`] on `session`, and a listener of its group with it.
    fn new(session: &z_owned_session_t, id: &str) -> Self {
        let group = join(session, GROUP, id).expect("a member joins");
        let told: &'static Told = Box::leak(Box::default());
        // SAFETY: the closure is a local handed on, and its context is 'static.
        let listens = unsafe {
            let mut closure: wz_capi_c_owned_closure_group_event_t = std::mem::zeroed();
            wz_capi_c_closure_group_event(
                &mut closure,
                Some(tell),
                None,
                (told as *const Told).cast_mut().cast(),
            );
            wz_capi_c_group_subscribe(
                wz_capi_c_group_loan(&group),
                (&mut closure as *mut wz_capi_c_owned_closure_group_event_t)
                    .cast::<wz_capi_c_moved_closure_group_event_t>(),
            )
        };
        assert_eq!(listens, Z_OK);
        Self { group, told }
    }

    fn loan(&self) -> *const wz_capi_c_loaned_group_t {
        // SAFETY: a group of the test's, live for the borrow.
        unsafe { wz_capi_c_group_loan(&self.group) }
    }

    /// The ids of the group's view, in its order, as many as its size says.
    fn view(&self) -> Vec<String> {
        unsafe extern "C" fn push(member: *const wz_capi_c_loaned_member_t, ids: *mut c_void) {
            // SAFETY: the context is the list below, lent for the call; the member is the door's.
            unsafe {
                (*ids.cast::<Vec<String>>())
                    .push(id_by(|view| wz_capi_c_member_get_id(member, view)));
            }
        }
        let mut ids: Vec<String> = Vec::new();
        // SAFETY: the closure is a local handed on, called inside the call alone.
        unsafe {
            let mut closure: wz_capi_c_owned_closure_member_t = std::mem::zeroed();
            wz_capi_c_closure_member(
                &mut closure,
                Some(push),
                None,
                (&mut ids as *mut Vec<String>).cast(),
            );
            assert_eq!(
                wz_capi_c_group_get_view(
                    self.loan(),
                    (&mut closure as *mut wz_capi_c_owned_closure_member_t)
                        .cast::<wz_capi_c_moved_closure_member_t>(),
                ),
                Z_OK
            );
            assert_eq!(wz_capi_c_group_get_size(self.loan()), ids.len());
        }
        ids
    }

    /// The id of the group's leader.
    fn leader(&self) -> String {
        // SAFETY: the leader is a local the door fills in, dropped here once read.
        unsafe {
            let mut leader: wz_capi_c_owned_member_t = std::mem::zeroed();
            assert_eq!(wz_capi_c_group_get_leader(self.loan(), &mut leader), Z_OK);
            let id = id_by(|view| wz_capi_c_member_get_id(wz_capi_c_member_loan(&leader), view));
            wz_capi_c_member_drop(
                (&mut leader as *mut wz_capi_c_owned_member_t).cast::<wz_capi_c_moved_member_t>(),
            );
            id
        }
    }

    fn told(&self) -> Vec<String> {
        self.told.lock().unwrap().clone()
    }

    fn leave(mut self) {
        // SAFETY: a group of the test's, moved in.
        unsafe {
            wz_capi_c_group_drop(
                (&mut self.group as *mut wz_capi_c_owned_group_t).cast::<wz_capi_c_moved_group_t>(),
            );
            assert!(!wz_capi_c_internal_group_check(&self.group), "a gravestone");
        }
    }
}

/// Member `id` joins `group` on `session`, which consumes the member whatever it answers.
fn join(
    session: &z_owned_session_t,
    group: &str,
    id: &str,
) -> Result<wz_capi_c_owned_group_t, ZResult> {
    let mut member = member(id, |_| ()).expect("a member");
    on_key(group, |ke| {
        // SAFETY: the group and the member are locals; the session and the key stand for the call.
        unsafe {
            let mut joined: wz_capi_c_owned_group_t = std::mem::zeroed();
            let code = wz_capi_c_group_join(
                &mut joined,
                z_session_loan(session),
                ke,
                (&mut member as *mut wz_capi_c_owned_member_t).cast::<wz_capi_c_moved_member_t>(),
            );
            assert!(!wz_capi_c_internal_member_check(&member), "consumed");
            match code {
                Z_OK => Ok(joined),
                refused => Err(refused),
            }
        }
    })
}

/// Two sessions that met join one group, one after the other, and each finds the other: both views
/// list the two ids, both name the greatest the leader, and each listener is told once that the
/// other joined, with the record it stated. The first is told at once, and the second by the
/// first's beacon. When one is gone its lease runs out at the other, no sooner than the lease after
/// its last beacon, which is told once and takes it off the view and the lead. Turned red by a
/// member that is not announced, a beacon that is not published or carries no record, a lease that
/// is not watched, or an event told twice.
#[test]
fn two_sessions_of_one_group_see_each_other_come_and_go() {
    across(|world, first, second| {
        let a = Joined::new(first, "a");
        world.turns_to_rest();
        assert_eq!(a.view(), ["a"], "alone");
        // SAFETY: a group of the test's, live for the calls.
        unsafe {
            assert_eq!(id_by(|view| wz_capi_c_group_get_id(a.loan(), view)), GROUP);
            assert_eq!(
                id_by(|view| wz_capi_c_group_get_local_member_id(a.loan(), view)),
                "a"
            );
        }
        let b = Joined::new(second, "b");
        world.turns_to_rest();
        assert_eq!(a.view(), ["a", "b"], "announced");
        world.run_ms(BEACON_MS + 100);
        for joined in [&a, &b] {
            assert_eq!(joined.view(), ["a", "b"]);
            assert_eq!(joined.leader(), "b");
        }
        assert_eq!(b.told(), ["join a for 1000"]);

        b.leave();
        world.run_ms(LEASE_MS - 200);
        assert_eq!(a.view(), ["a", "b"], "its lease runs on");
        world.run_ms(2 * LEASE_MS);
        assert_eq!(a.view(), ["a"]);
        assert_eq!(a.leader(), "a");
        assert_eq!(a.told(), ["join b for 1000", "expired b"]);
        a.leave();
    });
}

/// Two members of one group on one session that nobody dialled find each other through the
/// session's own plane, and stay found for as long as their beacons come. Turned red by a beacon
/// that does not reach the session's own subscribers, which has each expire the other.
#[test]
fn two_members_of_one_session_stay_found_by_their_beacons() {
    let (world, session) = alone();
    let (x, y) = (Joined::new(&session, "x"), Joined::new(&session, "y"));
    world.run_ms(6 * LEASE_MS);
    for (joined, told) in [(&x, "join y for 1000"), (&y, "join x for 1000")] {
        assert_eq!(joined.view(), ["x", "y"]);
        assert_eq!(joined.told(), [told]);
    }
    y.leave();
    x.leave();
    world.end([session]);
}

/// Two clients that share no link are one group with the peer that keeps them in its south: what
/// each hears of the other passes through it. All three views list the three, and name the same
/// leader; when it is gone, session and all, the two that stay name the next greatest. Turned red
/// by a peer that does not route an announcement, a beacon or the query for a record from one
/// client to the other.
#[cfg(feature = "router-node")]
#[test]
fn two_clients_and_the_peer_between_them_are_one_group() {
    let (world, node, [first, last]) = two_clients_of(&[("gateway", SOUTH_OF_CLIENTS.to_owned())]);
    let m = Joined::new(&node, "m");
    let a = Joined::new(&first, "a");
    let z = Joined::new(&last, "z");
    world.run_ms(LEASE_MS);
    for joined in [&m, &a, &z] {
        assert_eq!(joined.view(), ["a", "m", "z"]);
        assert_eq!(joined.leader(), "z");
    }

    z.leave();
    world.let_go([last]);
    world.run_ms(3 * LEASE_MS);
    for joined in [&m, &a] {
        assert_eq!(joined.view(), ["a", "m"]);
        assert_eq!(joined.leader(), "m");
    }
    assert_eq!(
        m.told(),
        ["join a for 1000", "join z for 1000", "expired z"]
    );
    a.leave();
    m.leave();
    world.end([first, node]);
}

/// A member's options are the program's size: read no further than it, the defaults written no
/// further, and their info taken with them even where a byte past this build's struct, or the
/// reserved member, refuses them. Turned red by options read as this build's struct whatever their
/// size, or by a refusal that leaves the info the program's.
#[test]
fn a_members_options_are_the_programs_size() {
    let made = |options: *const wz_capi_c_member_options_t| {
        on_key("a", |ke| {
            // SAFETY: the member is a local, moved in where it was made; the id stands for the
            // call, and the options hold their `struct_size` bytes.
            unsafe {
                let mut member: wz_capi_c_owned_member_t = std::mem::zeroed();
                let code = wz_capi_c_member_new(&mut member, ke, options.cast_mut());
                assert_eq!(wz_capi_c_internal_member_check(&member), code == Z_OK);
                wz_capi_c_member_drop((&raw mut member).cast::<wz_capi_c_moved_member_t>());
                code
            }
        })
    };
    let whole = wz_capi_c_member_options_t::default();
    crate::sized_in::the_size_rule_holds::<wz_capi_c_member_options_t>(&whole, Z_OK, made);

    for (reserved, past) in [(1, 0), (0, 1)] {
        // The second struct's first word is the set byte past the first, where the first says it
        // is longer.
        let mut stated = [
            wz_capi_c_member_options_t {
                struct_size: whole.struct_size + past,
                reserved: [reserved, 0, 0, 0, 0, 0, 0],
                ..Default::default()
            },
            wz_capi_c_member_options_t {
                struct_size: usize::MAX,
                ..Default::default()
            },
        ];
        // SAFETY: the info is a local, moved into the options, which hold their `struct_size`
        // bytes.
        unsafe {
            let mut info: crate::abi::z_owned_string_t = std::mem::zeroed();
            assert_eq!(
                crate::string::z_string_copy_from_str(&mut info, c"info".as_ptr()),
                Z_OK
            );
            stated[0].info = (&raw mut info).cast();
            assert_eq!(made(stated.as_ptr()), WZ_CAPI_C_E_UNSUPPORTED);
            assert!(
                !crate::string::z_internal_string_check(&info),
                "the info was taken"
            );
        }
    }
}

/// What no member or group is: an id that is a pattern, as upstream refuses it, and a priority
/// outside 1 to 7. The bounds themselves are members. Turned red by a priority read as some named
/// one, or a pattern taken for a key.
#[test]
fn a_member_or_a_group_out_of_its_domain_is_refused() {
    assert_eq!(member("a/*", |_| ()).err(), Some(Z_EINVAL));
    let (world, session) = alone();
    assert_eq!(join(&session, "wz/**", "a").err(), Some(Z_EINVAL));
    world.end([session]);
    for (priority, refused) in [
        (-1, Some(Z_EINVAL)),
        (0, Some(Z_EINVAL)),
        (1, None),
        (7, None),
        (8, Some(Z_EINVAL)),
    ] {
        let made = member("a", |options| options.priority = priority);
        assert_eq!(made.as_ref().err(), refused.as_ref(), "{priority}");
        if let Ok(mut member) = made {
            // SAFETY: a member of the test's, moved in.
            unsafe {
                wz_capi_c_member_drop(
                    (&mut member as *mut wz_capi_c_owned_member_t)
                        .cast::<wz_capi_c_moved_member_t>(),
                );
            }
        }
    }
}
