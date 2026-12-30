// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A scouting group a test stands up on its own thread, which a `z_scout`'s window and the lookup
//! of a `z_open` that names no locator ask in place of the host's sockets: the engine's scout over
//! one datagram socket (`wz_capi_coop::scout_datagram`), whose socket is the group's. A Scout is
//! answered as it is sent, by the Hello the group holds then, and a window's wait passes on the
//! test's time, so no scout here reads a socket, a route or a clock of the host's. The interface a
//! Scout leaves by is the host's own matter and is not this group's.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::rc::Rc;

use wz_capi_coop::look_up::LookupPort;
use wz_capi_coop::scout_datagram::{scout_window, LookSocket};
use wz_capi_coop::ClockSource;
use wz_capi_port::ScoutAsk;
use wz_runtime_coop::erased_socket::Present;
use wz_runtime_coop::read_right::ReadRight;
use wz_runtime_coop::session_drive::NoWaits;
use wz_runtime_coop::udp_link::{DatagramSocket, Received};
use wz_session_core::caps;
use wz_session_core::scouting_host::held_hello::HeldHello;

/// The scouting message id of a Scout, in the low bits of its header.
const S_MID_SCOUT: u8 = 0x01;

std::thread_local! {
    /// The group the calling thread's scouts ask, where a test stands one up.
    static GROUP: RefCell<Option<Rc<Group>>> = const { RefCell::new(None) };
}

/// What a socket of the group has to read.
struct Open {
    socket: u32,
    waiting: VecDeque<Vec<u8>>,
}

/// What a test has a window's wait run.
type Beside = Box<dyn FnOnce(&Group)>;

/// The group, and the sockets that ask it now.
pub(crate) struct Group {
    /// The test's time moved on by a wait of so many milliseconds.
    passes: Box<dyn Fn(u64)>,
    hello: RefCell<Option<Vec<u8>>>,
    scouts: Cell<usize>,
    sockets: RefCell<Vec<Open>>,
    named: Cell<u32>,
    beside: RefCell<Option<Beside>>,
    /// How long each look at a socket with nothing to read takes, in milliseconds.
    look_ms: Cell<u64>,
    /// Whether a socket opens to ask the group.
    opens: Cell<bool>,
}

impl Group {
    /// Answer each Scout from here on with `hello`, or with nothing.
    pub(crate) fn answers(&self, hello: Option<Vec<u8>>) {
        *self.hello.borrow_mut() = hello;
    }

    /// Send `datagram` to every socket that asks the group now.
    pub(crate) fn says(&self, datagram: &[u8]) {
        for open in self.sockets.borrow_mut().iter_mut() {
            open.waiting.push_back(datagram.to_vec());
        }
    }

    /// Have the next wait of a window run `beside` before it passes.
    pub(crate) fn beside_the_next_wait(&self, beside: impl FnOnce(&Self) + 'static) {
        *self.beside.borrow_mut() = Some(Box::new(beside));
    }

    /// Have each look at a socket with nothing to read take `ms` of the test's time from here on:
    /// for an open, which looks between waits of its own that the group sees nothing of.
    pub(crate) fn each_look_takes(&self, ms: u64) {
        self.look_ms.set(ms);
    }

    /// Have no socket open to ask the group from here on.
    pub(crate) fn opens_no_socket(&self) {
        self.opens.set(false);
    }

    /// How many Scouts the group was sent.
    pub(crate) fn scouts(&self) -> usize {
        self.scouts.get()
    }

    /// What `read` makes of the datagrams waiting for `socket`.
    fn waiting<R>(&self, socket: u32, read: impl FnOnce(&mut VecDeque<Vec<u8>>) -> R) -> Option<R> {
        let mut sockets = self.sockets.borrow_mut();
        let open = sockets.iter_mut().find(|open| open.socket == socket)?;
        Some(read(&mut open.waiting))
    }
}

/// The calling thread's group.
fn here() -> Option<Rc<Group>> {
    GROUP.with(|group| group.borrow().clone())
}

/// Whether the calling thread's scouts ask a group of the test's.
pub(crate) fn stands() -> bool {
    here().is_some()
}

/// The calls of the group's sockets for an open's lookup, where the calling thread has a group.
pub(crate) fn lookup() -> Option<LookupPort> {
    stands().then(LookupPort::of::<LookSocket<GroupSocket>>)
}

/// A scout's window over a socket of the calling thread's group, read into `bytes` and each Hello
/// handed to `on_hello`: why none opened, where none did.
pub(crate) fn window(
    clock: &impl ClockSource,
    ask: ScoutAsk,
    bytes: &mut [u8],
    on_hello: impl FnMut(HeldHello<'_>, &mut [u8]),
) -> Result<(), wz_session_core::transport_refusal::LinkOpenError> {
    scout_window::<GroupSocket, _>(clock, ask, bytes, caps::SCOUT_RECORD_BYTES, on_hello)
}

/// The group a test stood up on its thread, which is gone when this is.
pub(crate) struct ScoutingGroup(Rc<Group>);

impl ScoutingGroup {
    /// A group the calling thread's scouts ask from here on, a window's waits passing by
    /// `passes`. Nobody answers there.
    pub(crate) fn on(passes: impl Fn(u64) + 'static) -> Self {
        let group = Rc::new(Group {
            passes: Box::new(passes),
            hello: RefCell::new(None),
            scouts: Cell::new(0),
            sockets: RefCell::new(Vec::new()),
            named: Cell::new(0),
            beside: RefCell::new(None),
            look_ms: Cell::new(0),
            opens: Cell::new(true),
        });
        let before = GROUP.with(|here| here.borrow_mut().replace(Rc::clone(&group)));
        assert!(before.is_none(), "one group stands on a thread at a time");
        Self(group)
    }
}

impl core::ops::Deref for ScoutingGroup {
    type Target = Group;

    fn deref(&self) -> &Group {
        &self.0
    }
}

impl Drop for ScoutingGroup {
    fn drop(&mut self) {
        GROUP.with(|here| here.borrow_mut().take());
    }
}

/// A socket that asks the group of the thread it was bound on, by its name there.
struct GroupSocket(u32);

impl DatagramSocket for GroupSocket {
    type Error = ();
    type Net = ();
    type Carried = Present;
    type Waits = NoWaits;

    fn bind(_net: &(), _at: SocketAddr) -> Result<Self, ()> {
        let group = here().filter(|group| group.opens.get()).ok_or(())?;
        let socket = group.named.get();
        group.named.set(socket + 1);
        group.sockets.borrow_mut().push(Open {
            socket,
            waiting: VecDeque::new(),
        });
        Ok(Self(socket))
    }

    fn local(&self) -> SocketAddr {
        SocketAddr::from(([192, 0, 2, 9], 7446))
    }

    fn send_to(&self, _to: SocketAddr, bytes: &[u8]) -> Result<(), ()> {
        let group = here().ok_or(())?;
        if bytes
            .first()
            .is_some_and(|header| header & 0x1f == S_MID_SCOUT)
        {
            group.scouts.set(group.scouts.get() + 1);
            if let Some(hello) = group.hello.borrow().clone() {
                group.waiting(self.0, |waiting| waiting.push_back(hello));
            }
        }
        Ok(())
    }

    fn wait_readable(&self, timeout_ms: core::ffi::c_int) {
        let Some(group) = here() else { return };
        let beside = group.beside.borrow_mut().take();
        if let Some(beside) = beside {
            beside(&group);
        }
        if group.waiting(self.0, |waiting| waiting.is_empty()) == Some(true) {
            (group.passes)(u64::try_from(timeout_ms).unwrap_or(0));
        }
    }

    fn times_out(&self) -> bool {
        false
    }

    fn recv_waiting_by(
        &self,
        right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, ()> {
        self.try_recv_by(right, buf)
    }

    fn try_recv_by(&self, _right: ReadRight<'_>, buf: &mut [u8]) -> Result<Option<Received>, ()> {
        let group = here().ok_or(())?;
        let Some(datagram) = group.waiting(self.0, VecDeque::pop_front).ok_or(())? else {
            if group.look_ms.get() > 0 {
                (group.passes)(group.look_ms.get());
            }
            return Ok(None);
        };
        let len = datagram.len().min(buf.len());
        buf[..len].copy_from_slice(&datagram[..len]);
        Ok(Some(Received::copied(
            datagram.len(),
            buf.len(),
            self.local(),
        )))
    }

    fn lost_cause_of(_: &()) -> Option<wz_session_core::link::LostCause> {
        None
    }

    fn lost_datagram(_: &()) -> Option<wz_runtime_coop::datagram_loss::DatagramLoss> {
        None
    }

    fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
        DatagramSocket::local(self)
    }

    fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
        false
    }
}

impl Drop for GroupSocket {
    fn drop(&mut self) {
        if let Some(group) = here() {
            group
                .sockets
                .borrow_mut()
                .retain(|open| open.socket != self.0);
        }
    }
}

#[cfg(all(test, feature = "time-base"))]
mod tests {
    use core::ffi::c_void;
    use std::cell::{Cell, RefCell};
    use std::ffi::CString;
    use std::sync::Arc;

    use super::ScoutingGroup;
    use crate::config::ConfigState;
    use crate::result::{
        ZResult, Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN, Z_ERR_SCOUT_NO_RESULTS,
        Z_ERR_TRANSPORT_OPEN_FAILED, Z_OK,
    };
    use crate::scout::{
        z_closure_hello, z_closure_hello_move, z_hello_zid, z_loaned_hello_t,
        z_owned_closure_hello_t, z_scout, Z_CONFIG_MULTICAST_LOCATOR_KEY,
        Z_CONFIG_SCOUTING_TIMEOUT_KEY,
    };
    use crate::time_base::zext_config_set_time_base;
    use crate::world_time::WorldTime;
    use crate::{
        z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
        z_owned_session_t, zp_config_insert,
    };
    use wz_host_test_support::still_clock::StillClock;
    use wz_session_core::placed::ValuePlace;
    use wz_session_core::policy::{LookupAfterLoss, SessionPolicy};
    use wz_session_core::scouting_host::window::IDLE_WAIT_MS;

    /// The most reads of a time that stands still.
    const LOOKS: usize = 1 << 14;

    /// The locator each Hello of these tests names.
    const AT: &str = "tcp/192.0.2.1:7447";

    /// The zids of two nodes in their wire form.
    const NODE: [u8; 4] = [0x5a, 0x11, 0x0d, 0x0e];
    const OTHER: [u8; 4] = [0x5a, 0x11, 0x0d, 0x0f];

    /// How long the scouts of these tests ask.
    const BUDGET_MS: u64 = 500;

    /// The zid of `wire`, as a scout hands one over.
    fn id(wire: &[u8]) -> [u8; 16] {
        let mut id = [0; 16];
        id[..wire.len()].copy_from_slice(wire);
        id
    }

    /// A peer's Hello naming `zid` in its wire form and the one locator `at`.
    fn hello(zid: &[u8], at: &str) -> Vec<u8> {
        const S_MID_HELLO: u8 = 0x02;
        const L_FLAG: u8 = 0x20;
        const PEER: u8 = 0b01;
        let zid_len = u8::try_from(zid.len() - 1).expect("a zid of at most sixteen bytes");
        let mut bytes = vec![S_MID_HELLO | L_FLAG, 0x09, PEER | (zid_len << 4)];
        bytes.extend_from_slice(zid);
        bytes.push(1);
        bytes.push(u8::try_from(at.len()).expect("a short locator"));
        bytes.extend_from_slice(at.as_bytes());
        bytes
    }

    /// A time only the waits of a group's windows move ([`group_of`]).
    fn standing() -> Arc<WorldTime> {
        Arc::new(WorldTime::of(StillClock::new(LOOKS)))
    }

    /// A group whose windows' waits move `time`.
    fn group_of(time: &Arc<WorldTime>) -> ScoutingGroup {
        let time = Arc::clone(time);
        ScoutingGroup::on(move |ms| time.advance_ms(ms))
    }

    /// The answer of a `z_open` of a client whose config names no locator, scouting for
    /// `BUDGET_MS` of `time`.
    fn open_that_scouts(time: &WorldTime) -> ZResult {
        open_of(scouting(time, BUDGET_MS))
    }

    /// What `z_open` answers for `config`.
    fn open_of(mut config: z_owned_config_t) -> ZResult {
        // SAFETY: a zeroed handle is the null one, which the open overwrites, and a config the
        // open consumes.
        unsafe {
            let mut session: z_owned_session_t = core::mem::zeroed();
            z_open(&mut session, z_config_move(&mut config), core::ptr::null())
        }
    }

    /// A `z_open` whose config names no locator scouts for one for its budget and fails with
    /// `_Z_ERR_SCOUT_NO_RESULTS` where nobody answers, as pico's does
    /// (`vendor/zenoh-pico/src/net/session.c` @
    /// `ret = _z_locators_by_scout(config, zid, &connect_locators);`), the budget one of the time
    /// base its config names, which each look of the open moves on. Turned red by an open that
    /// refuses such a config unasked, one that answers inside its budget, or one whose lookup reads
    /// the host's clock, by whose budget this time is far past it.
    #[test]
    fn an_open_with_no_locator_scouts_for_its_budget_of_the_programs_time() {
        const LOOK_MS: u64 = 1;
        let time = standing();
        let group = group_of(&time);
        group.each_look_takes(LOOK_MS);
        assert_eq!(open_that_scouts(&time), Z_ERR_SCOUT_NO_RESULTS);
        assert_eq!(group.scouts(), 1, "it asked once");
        let ended = time.now_ms();
        assert!(
            (BUDGET_MS..=BUDGET_MS + LOOK_MS).contains(&ended),
            "a budget of {BUDGET_MS} ms ended at {ended} ms"
        );
    }

    /// A `z_open` whose config names no locator and turns multicast scouting off is refused with
    /// `_Z_ERR_SCOUT_NO_RESULTS` at once, asking nobody, with a node there to answer; a `z_scout`
    /// under the same config, which is the program's own ask, finds it. Turned red by an open that
    /// asks the group past the key, and by a scout that reads it.
    #[test]
    fn an_open_told_not_to_scout_asks_nobody_and_a_scout_still_does() {
        let told_not_to = |time: &WorldTime| {
            let mut config = scouting(time, BUDGET_MS);
            // SAFETY: a live config and a C string.
            let stated = unsafe {
                zp_config_insert(
                    z_config_loan_mut(&mut config),
                    crate::config::MULTICAST_SCOUTING_KEY,
                    c"false".as_ptr(),
                )
            };
            assert_eq!(stated, Z_OK);
            config
        };
        let time = standing();
        let group = group_of(&time);
        group.each_look_takes(1);
        group.answers(Some(hello(&NODE, AT)));
        assert_eq!(open_of(told_not_to(&time)), Z_ERR_SCOUT_NO_RESULTS);
        assert_eq!(group.scouts(), 0, "nobody was asked");
        assert_eq!(time.now_ms(), 0, "nor waited for");
        let found = RefCell::new(Vec::new());
        let on_zid = |zid| found.borrow_mut().push(zid);
        let mut config = told_not_to(&time);
        // SAFETY: live values the scout consumes.
        let answered = telling(&on_zid, |closure| unsafe {
            z_scout(
                z_config_move(&mut config),
                z_closure_hello_move(closure),
                core::ptr::null(),
            )
        });
        assert_eq!(answered, Z_OK);
        assert_eq!(group.scouts(), 1, "the program's own ask");
        assert_eq!(*found.borrow(), [id(&NODE)]);
    }

    /// An open that scouts goes to the locators of the node that answers: one that names a link no
    /// build carries is refused for its scheme, as zenoh-pico refuses it where the config names it,
    /// and at the answer, not at the scout's end. Turned red by an open that dials nothing it
    /// found, or one that waits its budget out with an answer read.
    #[test]
    fn an_open_that_scouts_goes_to_the_locator_the_answer_names() {
        let time = standing();
        let group = group_of(&time);
        group.each_look_takes(1);
        group.answers(Some(hello(&NODE, "nolink/192.0.2.1:7447")));
        assert_eq!(open_that_scouts(&time), Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN);
        assert_eq!(group.scouts(), 1, "it asked once");
        assert!(time.now_ms() < BUDGET_MS, "it ended at the answer");
    }

    /// A plain session's lookup looks again after a loss, as zenoh-pico's reopen runs its whole
    /// open again, and one whose policy says otherwise does not (the CONTROL). Turned red by the
    /// policy read for another original, or left out of the lookup.
    #[test]
    fn a_plain_sessions_lookup_looks_again_after_a_loss() {
        let looks_again = |policy: &SessionPolicy| {
            let mut place = core::mem::MaybeUninit::uninit();
            let asked = crate::scout::look_ask(
                &crate::scout::look_stated(&ConfigState::default()).expect("the defaults are read"),
                policy,
                ValuePlace::new(&mut place),
            )
            .expect("the default group is one to scout on");
            let wz_capi_coop::DialFrom::LookedUp(ask) = &*asked else {
                panic!("a lookup writes its ask");
            };
            ask.after_loss
        };
        let mut policy = crate::session::opening_policy();
        assert!(looks_again(&policy));
        policy
            .select_lookup_after_loss(LookupAfterLoss::Off)
            .expect("a plain build admits either value");
        assert!(!looks_again(&policy), "CONTROL");
    }

    /// The door a test scouts through: `z_scout`, or `zext_scout_in` over storage of the call's.
    #[derive(Clone, Copy, Debug)]
    enum Door {
        Own,
        #[cfg(feature = "scout-storage")]
        Lent,
    }

    const DOORS: &[Door] = &[
        Door::Own,
        #[cfg(feature = "scout-storage")]
        Door::Lent,
    ];

    /// A config that scouts for `budget_ms` of `time`.
    fn scouting(time: &WorldTime, budget_ms: u64) -> z_owned_config_t {
        let budget = CString::new(budget_ms.to_string()).expect("a number has no NUL");
        // SAFETY: a zeroed handle is the null one, which the default overwrites; the text and the
        // time base stand for the calls.
        unsafe {
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut config),
                    Z_CONFIG_SCOUTING_TIMEOUT_KEY,
                    budget.as_ptr()
                ),
                Z_OK
            );
            assert_eq!(
                zext_config_set_time_base(z_config_loan_mut(&mut config), time.loan()),
                Z_OK
            );
            config
        }
    }

    /// What a scout's callback does with each zid it is told.
    type OnZid<'a> = &'a dyn Fn([u8; 16]);

    /// A scout's closure: whom it tells, and how often the scout let it go.
    struct Told<'a> {
        on_zid: OnZid<'a>,
        let_go: Cell<usize>,
    }

    unsafe extern "C" fn tell(hello: *mut z_loaned_hello_t, context: *mut c_void) {
        // SAFETY: the context is the `Told` of a scout this frame's caller has not left, and the
        // Hello is lent for the call.
        unsafe { ((*context.cast::<Told<'_>>()).on_zid)(z_hello_zid(hello).id) };
    }

    unsafe extern "C" fn let_go(context: *mut c_void) {
        // SAFETY: as `tell`.
        let told = unsafe { &*context.cast::<Told<'_>>() };
        told.let_go.set(told.let_go.get() + 1);
    }

    /// What `scouts` answers for a closure that tells `on_zid`, which it lets go of once.
    fn telling(
        on_zid: OnZid<'_>,
        scouts: impl FnOnce(&mut z_owned_closure_hello_t) -> ZResult,
    ) -> ZResult {
        let told = Told {
            on_zid,
            let_go: Cell::new(0),
        };
        // SAFETY: a zeroed handle is the null one, which the constructor overwrites; the context
        // outlives the scout.
        let mut closure = unsafe {
            let mut closure: z_owned_closure_hello_t = core::mem::zeroed();
            let context = (&raw const told).cast_mut().cast::<c_void>();
            let made = z_closure_hello(&mut closure, Some(tell), Some(let_go), context);
            assert_eq!(made, Z_OK);
            closure
        };
        let answered = scouts(&mut closure);
        assert_eq!(told.let_go.get(), 1, "the scout let its closure go once");
        answered
    }

    /// Scout through `door` for `budget_ms` of `time`, `on_zid` told each node found.
    fn scout(door: Door, time: &WorldTime, budget_ms: u64, on_zid: OnZid<'_>) -> ZResult {
        let mut config = scouting(time, budget_ms);
        match door {
            // SAFETY: live values the scout consumes.
            Door::Own => telling(on_zid, |closure| unsafe {
                z_scout(
                    z_config_move(&mut config),
                    z_closure_hello_move(closure),
                    core::ptr::null(),
                )
            }),
            #[cfg(feature = "scout-storage")]
            Door::Lent => {
                let need = storage_size(&config);
                let mut storage = vec![Aligned([0; 16]); need.div_ceil(16)];
                scout_in(config, &mut storage, need, on_zid)
            }
        }
    }

    /// Storage a test lends a scout's window, aligned as the window asks.
    #[cfg(feature = "scout-storage")]
    #[repr(C, align(16))]
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    struct Aligned([u8; 16]);

    /// The bytes `zext_scout_storage_size` answers for a scout of `config`.
    #[cfg(feature = "scout-storage")]
    fn storage_size(config: &z_owned_config_t) -> usize {
        let mut need = 0usize;
        // SAFETY: a live config, and a place of this frame.
        let sized = unsafe {
            crate::scout::zext_scout_storage_size(crate::z_config_loan(config), &mut need)
        };
        assert_eq!(sized, Z_OK);
        need
    }

    /// Scout with `config` through `zext_scout_in` over the first `len` bytes of `storage`.
    #[cfg(feature = "scout-storage")]
    fn scout_in(
        mut config: z_owned_config_t,
        storage: &mut [Aligned],
        len: usize,
        on_zid: OnZid<'_>,
    ) -> ZResult {
        assert!(len <= core::mem::size_of_val(storage));
        // SAFETY: live values the scout consumes, and `len` bytes of the test's nothing else reaches
        // during the call.
        telling(on_zid, |closure| unsafe {
            crate::scout::zext_scout_in(
                z_config_move(&mut config),
                z_closure_hello_move(closure),
                core::ptr::null(),
                storage.as_mut_ptr().cast(),
                len,
            )
        })
    }

    /// A scout with no socket to ask from is refused at once as a link that did not open, for the
    /// socket the host did not give, whether or not its locator names the interface, no Scout sent;
    /// the CONTROL is the same two scouts of a group a socket opens for. Turned red by a scout that
    /// answers success for a window that never began, or that blames a locator that reads.
    #[test]
    fn a_scout_with_no_socket_to_ask_from_is_refused() {
        for locator in [c"udp/224.0.0.224:7446#iface=named", c"udp/224.0.0.224:7446"] {
            let time = standing();
            let group = group_of(&time);
            let ask = || {
                let mut config = scouting(&time, BUDGET_MS);
                // SAFETY: live values, which the scout consumes.
                unsafe {
                    assert_eq!(
                        zp_config_insert(
                            z_config_loan_mut(&mut config),
                            Z_CONFIG_MULTICAST_LOCATOR_KEY,
                            locator.as_ptr()
                        ),
                        Z_OK
                    );
                    telling(&|_| {}, |closure| {
                        z_scout(
                            z_config_move(&mut config),
                            z_closure_hello_move(closure),
                            core::ptr::null(),
                        )
                    })
                }
            };
            assert_eq!(ask(), Z_OK, "CONTROL: {locator:?}");
            let ended = time.now_ms();
            group.opens_no_socket();
            assert_eq!(ask(), Z_ERR_TRANSPORT_OPEN_FAILED, "{locator:?}");
            #[cfg(feature = "call-cause")]
            assert_eq!(
                crate::call_cause::last().why.kind,
                wz_session_core::link::LinkCauseKind::NoSocket,
                "{locator:?}"
            );
            assert_eq!(time.now_ms(), ended, "{locator:?}: it waited for nobody");
            assert_eq!(group.scouts(), 1, "{locator:?}: the CONTROL's");
        }
    }

    /// A scout asked from inside a scout's callback runs a window of its own for its whole budget
    /// and finds the node that answers it, as the scout around it did (the CONTROL). Turned red by
    /// a window that takes memory one scout at a time holds, which refuses the scout inside it.
    #[test]
    fn a_scout_asked_from_a_scouts_callback_runs_a_window_of_its_own() {
        for &door in DOORS {
            let time = standing();
            let group = group_of(&time);
            group.answers(Some(hello(&NODE, AT)));
            let outer = RefCell::new(Vec::new());
            let inner = RefCell::new(Vec::new());
            let answered = scout(door, &time, BUDGET_MS, &|zid| {
                outer.borrow_mut().push(zid);
                let from = time.now_ms();
                let scouted = scout(door, &time, BUDGET_MS, &|zid| inner.borrow_mut().push(zid));
                assert_eq!(scouted, Z_OK, "{door:?}: the scout in the callback");
                assert!(
                    time.now_ms() - from >= BUDGET_MS,
                    "{door:?}: a whole window"
                );
            });
            assert_eq!(answered, Z_OK, "{door:?}");
            assert_eq!(*outer.borrow(), [id(&NODE)], "{door:?}: CONTROL");
            assert_eq!(*inner.borrow(), [id(&NODE)], "{door:?}");
            assert_eq!(group.scouts(), 2, "{door:?}: each sent a Scout of its own");
        }
    }

    /// A `z_open` asked from inside a scout's callback runs its own lookup and goes to the locator
    /// the answer names, and the scout around it returns. Turned red by a scout that holds, while
    /// its callback runs, anything an open waits for.
    #[test]
    fn an_open_from_a_scouts_callback_looks_a_node_up() {
        for &door in DOORS {
            let time = standing();
            let group = group_of(&time);
            group.each_look_takes(1);
            group.answers(Some(hello(&NODE, "nolink/192.0.2.1:7447")));
            let opened = RefCell::new(Vec::new());
            let answered = scout(door, &time, BUDGET_MS, &|_| {
                opened.borrow_mut().push(open_that_scouts(&time));
            });
            assert_eq!(answered, Z_OK, "{door:?}");
            assert_eq!(
                *opened.borrow(),
                [Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN],
                "{door:?}"
            );
            assert_eq!(group.scouts(), 2, "{door:?}: each sent a Scout of its own");
        }
    }

    /// The zid of the `k`th of the nodes a test has answer.
    fn nth(k: usize) -> [u8; 4] {
        [0x5a, 0x22, 0x01, u8::try_from(k).expect("a few nodes")]
    }

    /// A Hello of the `k`th node naming each of `at`.
    fn hello_at(k: usize, at: &[String]) -> Vec<u8> {
        let first = at.first().expect("a node names a locator");
        let mut bytes = hello(&nth(k), first);
        // The count lies before the first locator's length.
        let count = bytes.len() - first.len() - 2;
        bytes[count] = u8::try_from(at.len()).expect("a count of one byte");
        for more in &at[1..] {
            bytes.push(u8::try_from(more.len()).expect("a length of one byte"));
            bytes.extend_from_slice(more.as_bytes());
        }
        bytes
    }

    /// Each node a scout told of, in order, with the locators it was told of it.
    type Nodes = Vec<([u8; 16], Vec<String>)>;

    /// Keeps each Hello it is told, copied, in the [`Nodes`] its context is.
    unsafe extern "C" fn keep_node(told: *mut z_loaned_hello_t, context: *mut c_void) {
        // SAFETY: the context is the `RefCell` of a scout this frame's caller has not left; the
        // Hello and its locators are lent for the call.
        unsafe {
            let locators = crate::scout::zp_hello_locators(told);
            let copies = (0..crate::string_array::z_string_array_len(locators))
                .map(|k| {
                    let view = &*crate::string_array::z_string_array_get(locators, k);
                    let text = core::slice::from_raw_parts(view._start, view._len);
                    String::from_utf8(text.to_vec()).expect("a locator is text")
                })
                .collect();
            (*context.cast::<RefCell<Nodes>>())
                .borrow_mut()
                .push((z_hello_zid(told).id, copies));
        }
    }

    /// A scout is told of every node that answers and every address each names, however many: forty
    /// nodes of one address, twenty of four addresses of a hundred bytes, which together are more
    /// than the bytes a window reads into, and one node of twelve addresses. Turned red by a window
    /// that keeps its Hellos in a room of its own, by count or by bytes, or a delivery that lends
    /// as many locators as a lookup keeps.
    #[test]
    fn a_scout_tells_of_every_node_and_every_address() {
        let long = |k: usize, n: usize| {
            let head = format!("tcp/node-{k}-address-{n}-");
            let padding = "a".repeat(95 - head.len());
            format!("{head}{padding}:7447")
        };
        let cases: [Vec<Vec<String>>; 3] = [
            (0..40)
                .map(|k| vec![format!("tcp/192.0.2.{k}:7447")])
                .collect(),
            (0..20)
                .map(|k| (0..4).map(|n| long(k, n)).collect())
                .collect(),
            vec![(0..12).map(|n| format!("tcp/192.0.2.{n}:7447")).collect()],
        ];
        for nodes in cases {
            let time = standing();
            let group = group_of(&time);
            let said: Vec<Vec<u8>> = nodes
                .iter()
                .enumerate()
                .map(|(k, at)| hello_at(k, at))
                .collect();
            group.beside_the_next_wait(move |group| said.iter().for_each(|one| group.says(one)));
            let mut config = scouting(&time, BUDGET_MS);
            let told: RefCell<Nodes> = RefCell::new(Vec::new());
            // SAFETY: a zeroed handle is the null one, which the constructor overwrites; the
            // context outlives the scout, which consumes the config and the closure.
            let answered = unsafe {
                let mut closure: z_owned_closure_hello_t = core::mem::zeroed();
                let context = (&raw const told).cast_mut().cast::<c_void>();
                let made = z_closure_hello(&mut closure, Some(keep_node), None, context);
                assert_eq!(made, Z_OK);
                z_scout(
                    z_config_move(&mut config),
                    z_closure_hello_move(&mut closure),
                    core::ptr::null(),
                )
            };
            assert_eq!(answered, Z_OK);
            let wanted: Nodes = nodes
                .into_iter()
                .enumerate()
                .map(|(k, at)| (id(&nth(k)), at))
                .collect();
            assert_eq!(told.into_inner(), wanted);
        }
    }

    /// A scout that begins while another's window is open runs its own to its end meanwhile, finds
    /// the node that answers it, and leaves the window around it as it was, which goes on and finds
    /// the node that answers after: what another thread's scout does beside one that runs, taken
    /// at the point where the two would meet. Turned red by a window that waits for the other's
    /// end, or that records in memory the other's holds.
    #[test]
    fn a_scout_does_not_wait_for_one_that_runs() {
        const LONG_MS: u64 = 6 * BUDGET_MS;
        for &door in DOORS {
            let time = standing();
            let group = group_of(&time);
            let beside = Arc::clone(&time);
            group.beside_the_next_wait(move |group| {
                group.answers(Some(hello(&NODE, AT)));
                let found = RefCell::new(Vec::new());
                let from = beside.now_ms();
                let scouted = scout(door, &beside, BUDGET_MS, &|zid| {
                    found.borrow_mut().push(zid)
                });
                let took = beside.now_ms() - from;
                assert_eq!(scouted, Z_OK, "{door:?}");
                assert_eq!(*found.borrow(), [id(&NODE)], "{door:?}");
                assert!(
                    (BUDGET_MS..=BUDGET_MS + u64::from(IDLE_WAIT_MS)).contains(&took),
                    "{door:?}: {took} ms beside a window of {LONG_MS} ms"
                );
                group.says(&hello(&OTHER, AT));
            });
            let found = RefCell::new(Vec::new());
            let scouted = scout(door, &time, LONG_MS, &|zid| found.borrow_mut().push(zid));
            assert_eq!(scouted, Z_OK, "{door:?}");
            assert_eq!(*found.borrow(), [id(&OTHER)], "{door:?}: the longer scout");
            assert!(time.now_ms() >= LONG_MS, "{door:?}: ran to its own end");
        }
    }

    /// A scout through `zext_scout_in` finds the node `z_scout` finds (the CONTROL), writes nothing
    /// outside the bytes `zext_scout_storage_size` answered, and holds nothing once it returns: the
    /// same storage zeroed and scouted again finds the same node. Turned red by a window laid past
    /// the size the door answers, or one that keeps what it needs anywhere but the storage it is
    /// lent.
    #[cfg(feature = "scout-storage")]
    #[test]
    fn a_scout_in_lent_storage_finds_what_z_scout_finds_and_holds_nothing_after() {
        let time = standing();
        let group = group_of(&time);
        group.answers(Some(hello(&NODE, AT)));
        let found = RefCell::new(Vec::new());
        let keep: OnZid<'_> = &|zid| found.borrow_mut().push(zid);
        assert_eq!(scout(Door::Own, &time, BUDGET_MS, keep), Z_OK);
        assert_eq!(found.take(), [id(&NODE)], "CONTROL: z_scout found the node");
        let need = {
            let mut config = scouting(&time, BUDGET_MS);
            let need = storage_size(&config);
            // SAFETY: the config is live and let go of once.
            unsafe { crate::z_config_drop(z_config_move(&mut config)) };
            need
        };
        assert!(need > 0);
        const PAST: Aligned = Aligned([0xA5; 16]);
        let held = need.div_ceil(16);
        let mut around = vec![PAST; held + 2];
        for round in 0..2 {
            let storage = &mut around[1..];
            let scouted = scout_in(scouting(&time, BUDGET_MS), storage, need, keep);
            assert_eq!(scouted, Z_OK, "round {round}");
            assert_eq!(found.take(), [id(&NODE)], "round {round}");
            let past = storage[held - 1].0[(need - 1) % 16 + 1..].iter();
            assert!(
                past.chain(&storage[held].0).all(|byte| *byte == 0xA5),
                "round {round}: nothing past the size answered is written"
            );
            storage[..held].fill(Aligned([0; 16]));
            storage[held - 1].0[(need - 1) % 16 + 1..].fill(0xA5);
            assert_eq!(around[0], PAST, "round {round}: nor anything before them");
        }
        assert_eq!(group.scouts(), 3, "each scout sent a Scout of its own");
    }
}
