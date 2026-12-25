// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The policies of a build: behaviour wz has that upstream does not, each switchable.
//!
//! # What a policy is
//!
//! A capability is a surface upstream also has; turning it on adds code. A policy is a
//! decision upstream does not make: what to do where upstream leaves the matter to the
//! operating system, or to nobody. Its default is always upstream's behaviour, so a build that
//! states nothing behaves as the original does, and the generator refuses an upstream defconfig
//! in which any policy is on.
//!
//! # Where the values come from
//!
//! Every policy is declared in `deploy/wz-config.toml` (`[[policy]]`: its kind, its values, the
//! upstream behaviour it departs from, its help). The generated [`crate::policy::SessionPolicy`]
//! holds one field for each, bound inside the build's domain of the policy, and its build
//! defaults ([`crate::policy::SessionPolicy::defaults`]) read `WZ_POLICY_<NAME>` from the build's environment, or
//! take upstream's behaviour when the build states none. For a Zephyr image the environment is
//! made from Kconfig; for a host build it is the resolved preset (`wz_config.py --resolve-env`).
//!
//! # Who reads a value
//!
//! A `SessionPolicy` is a snapshot. A creator (a runtime, a session, a link, an entity) resolves
//! the snapshot of its scope once, starting from the build defaults, and hands it to the machines
//! it creates; a machine reads its policies through the snapshot's accessors and never from the
//! build. The gate `policy_read_gate` (`scripts/wz-verify.sh`) refuses a read of the build defaults
//! anywhere but at a creator it lists.
//!
//! A policy is a value and not a cargo feature (C3): features unify across a dependency graph and
//! can only add code, and a policy changes behaviour. So one binary can hold every value its
//! domain allows, and a test names the one it is about by selecting it:
//!
//! ```ignore
//! let mut policy = SessionPolicy::defaults();
//! policy.select_multicast_loopback(MulticastLoopback::Off)?;
//! ```
//!
//! `scripts/lib/wz_config.py --check` fails when a crate reads a `WZ_POLICY_*` itself, so the
//! value a policy has is decided in one place.

use core::num::NonZeroU64;

use crate::policy_binding::in_build;

#[path = "policy_generated.rs"]
mod generated;

pub use generated::*;

/// How a session writes an Err, read off its policy where its writer is made: the key the Err
/// names (`reply-err-key`), the QoS it goes at (`reply-err-qos`) and whether one stands in the
/// place of a reply it cannot write (`unwritable-reply`). A build of one value of each holds no
/// byte of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ErrForm {
    /// The key an Err names.
    pub key: ReplyErrKey,
    /// The QoS an Err goes at.
    pub qos: ReplyErrQos,
    /// What a reply the session cannot write is answered by.
    pub unwritable: UnwritableReply,
}

impl ErrForm {
    /// The form `policy` states.
    pub const fn of(policy: &SessionPolicy) -> Self {
        Self {
            key: policy.reply_err_key(),
            qos: policy.reply_err_qos(),
            unwritable: policy.unwritable_reply(),
        }
    }

    /// Whether an Err stands in the place of a reply the session cannot write: where
    /// `unwritable-reply` answers so and the build writes an Err (`query-reply-err`). Known when the
    /// build is compiled where its domain holds one value, so nothing that writes such an Err is
    /// linked there.
    pub const fn answers_unwritable(self) -> bool {
        cfg!(feature = "query-reply-err")
            && matches!(in_build(self.unwritable), UnwritableReply::AnswerErr)
    }
}

/// How a session writes an Interest of its own, read off its policy where the Interest is
/// written: whether a liveliness interest asks for the key expressions too
/// (`liveliness-interest-keyexprs`) and whether a liveliness subscriber's carries the QoS
/// extension (`liveliness-interest-qos`). The form is the writing session's: every interest a
/// session asks goes in one form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InterestForm {
    /// What a liveliness interest asks for besides the tokens.
    pub keyexprs: LivelinessInterestKeyexprs,
    /// Whether a liveliness subscriber's Interest carries the QoS extension.
    pub qos: LivelinessInterestQos,
}

impl InterestForm {
    /// The form of a session at the build's defaults, zenoh-pico's.
    pub const DEFAULT: Self = Self {
        keyexprs: <LivelinessInterestKeyexprs as crate::policy_binding::PolicyValue>::DEFAULT,
        qos: <LivelinessInterestQos as crate::policy_binding::PolicyValue>::DEFAULT,
    };

    /// The form `policy` states.
    pub const fn of(policy: &SessionPolicy) -> Self {
        Self {
            keyexprs: policy.liveliness_interest_keyexprs(),
            qos: policy.liveliness_interest_qos(),
        }
    }
}

/// How a session writes the Request of a query it asks, read off its policy where the Request is
/// written: whether the Request carries the target its asker states (`request-target`) and how
/// it numbers the consolidation mode (`consolidation-numbering`). The form is the writing
/// session's, not the query's: every query a session asks goes in one form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueryForm {
    /// Whether a Request carries its asker's target.
    pub target: RequestTarget,
    /// How a Request numbers its consolidation mode.
    pub numbering: ConsolidationNumbering,
}

impl QueryForm {
    /// The form of a session at the build's defaults, zenoh-pico's.
    pub const DEFAULT: Self = Self {
        target: <RequestTarget as crate::policy_binding::PolicyValue>::DEFAULT,
        numbering: <ConsolidationNumbering as crate::policy_binding::PolicyValue>::DEFAULT,
    };

    /// The form `policy` states.
    pub const fn of(policy: &SessionPolicy) -> Self {
        Self {
            target: policy.request_target(),
            numbering: policy.consolidation_numbering(),
        }
    }

    /// Whether a Request written in this form carries the target its asker states.
    pub const fn carries_target(self) -> bool {
        matches!(in_build(self.target), RequestTarget::Carry)
    }
}

impl SendWithoutLink {
    /// Whether a write a session of role `whatami` made, which its link failed, is answered as the
    /// failed send it is: a client's under `refuse`, whose one link carries every write of its
    /// session, as zenoh-pico's client answers a write its link failed with the transport's error
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `_Z_RETURN_IF_ERR(_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, NULL));`). A peer's is not:
    /// it writes to each of its peers and answers by none of their writes
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, &curr_peer->_socket);`), and under `accept` no
    /// session's is, as zenoh's put answers nothing of its push.
    pub fn fails_unsent(self, whatami: crate::WhatAmI) -> bool {
        matches!(in_build(self), Self::Refuse) && whatami == crate::WhatAmI::Client
    }

    /// Whether a write a session makes while it holds no transport at all is answered as the
    /// failed send it is, whatever the session's role: under `refuse`, as zenoh-pico answers a
    /// write once its transport was cleared, its send finding none
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @ `ret = _Z_ERR_TRANSPORT_NOT_AVAILABLE;`)
    /// and its put answering that failure
    /// (`vendor/zenoh-pico/src/net/primitives.c` @ `ret = _Z_ERR_TRANSPORT_TX_FAILED;`). A
    /// peer that lost its last peer still holds its transport and is not asked. Under `accept`
    /// such a write is answered as sent, as zenoh's put is.
    pub fn refuses_unlinked(self) -> bool {
        matches!(in_build(self), Self::Refuse)
    }

    /// Whether a session of this build may refuse a write for want of a transport
    /// ([`Self::refuses_unlinked`]): the build's domain holds `refuse`.
    pub const MAY_REFUSE_UNLINKED: bool =
        <Self as crate::policy_binding::PolicyValue>::DOMAIN.contains_index(Self::Refuse as usize);

    /// Whether a session of this build may answer a write no link took as sent: the build's domain
    /// holds `accept`.
    pub const MAY_ACCEPT_UNLINKED: bool =
        <Self as crate::policy_binding::PolicyValue>::DOMAIN.contains_index(Self::Accept as usize);
}

impl SnResolution {
    /// The two-bit code the width has in an InitSyn and a Join (`seq_num_res`): zenoh's
    /// `Resolution` for a frame's sequence number, and zenoh-pico's `Z_SN_RESOLUTION`, which it
    /// puts in its InitSyn and its Join (`vendor/zenoh-pico/src/protocol/definitions/transport.c` @
    /// `msg._body._init._seq_num_res = Z_SN_RESOLUTION;`) and has fixed at `0x02`.
    /// The declaration states each width's code (`wire_codes`), which is the width's
    /// discriminant.
    pub const fn wire_code(self) -> u8 {
        self as u8
    }

    /// The width a two-bit `seq_num_res` code names, the inverse of [`Self::wire_code`]. Only
    /// the field's two bits are read, so every byte names a width: a sized Init or a Join carries
    /// the code in those bits, and a session settles on the smaller of two codes it holds.
    pub const fn from_wire_code(code: u8) -> Self {
        match code & 0x03 {
            0x00 => Self::Bits8,
            0x01 => Self::Bits16,
            0x02 => Self::Bits32,
            _ => Self::Bits64,
        }
    }

    /// Every width, in the order a test walks them.
    pub const WIDTHS: [Self; 4] = [Self::Bits32, Self::Bits8, Self::Bits16, Self::Bits64];

    /// The width as zenoh's configuration spells it, the value of
    /// `transport/link/tx/sequence_number_resolution`
    /// (`commons/zenoh-protocol/src/core/resolution.rs` @ `const S8: &'static str = "8bit";`
    /// and its three siblings).
    pub const fn zenoh_name(self) -> &'static str {
        match self {
            Self::Bits8 => "8bit",
            Self::Bits16 => "16bit",
            Self::Bits32 => "32bit",
            Self::Bits64 => "64bit",
        }
    }

    /// The width zenoh's configuration names `text`, or `None` for a text it refuses: the four
    /// spellings of [`Self::zenoh_name`] and nothing else, as upstream's deserializer takes them.
    pub fn from_zenoh_name(text: &str) -> Option<Self> {
        Self::WIDTHS
            .into_iter()
            .find(|width| width.zenoh_name() == text)
    }
}

impl LeaseExpiry {
    /// The millisecond at which the lease of a peer loses it under this rule, when nothing more is
    /// heard from it: it was last heard in the millisecond `heard_ms`, at or after the open at
    /// `open_ms` (`u64::MAX` for the instant before the clock's first), and it is held to
    /// `lease_ms`. A receipt since only moves it later, so a host
    /// holds it as the lease's due and reads it anew when that due comes; a receipt stamps its
    /// time under either rule, so the receive path reads none.
    ///
    /// Under `after-last-receipt` a whole lease after the end of the millisecond it was heard in,
    /// as zenoh's tracker expires a link it has read nothing on for the lease.
    ///
    /// Under `once-a-lease` the judgments fall a lease apart from the open, as zenoh-pico's lease
    /// task wakes a lease after each of its turns
    /// (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
    /// `_z_fut_fn_result_t _zp_unicast_lease_task_fn(void *ztu_arg, _z_executor_t *executor) {`):
    /// a judgment keeps a peer heard after the one before it, as that task keeps one whose receive
    /// marked it since its last turn (`if (curr_peer->common._received) {`), and the next loses
    /// it. So the peer is lost a lease after the first judgment at or after its last receipt, and
    /// the judgments that keep it need no turn of their own. A receipt in the judgment's own
    /// millisecond counts for that judgment and not the next, as one the task's turn found marked:
    /// whether it came before or after the turn within that millisecond is the race zenoh-pico's
    /// own mark and turn run. The open stands for the judgment before the first, so a peer heard
    /// only there is lost at the first, as zenoh-pico's first turn right after the open clears the
    /// mark its handshake left. A lease of zero, which the wire carries, is judged each millisecond.
    pub fn lost_at(self, open_ms: u64, heard_ms: u64, lease_ms: u64) -> u64 {
        match in_build(self) {
            Self::AfterLastReceipt => crate::dues::deadline_after(heard_ms, lease_ms),
            Self::OnceALease => {
                let lease = NonZeroU64::new(lease_ms).unwrap_or(NonZeroU64::MIN);
                // How far into its lease the last receipt came, counted from the millisecond after
                // a judgment, so that one at a judgment is the last of the lease it ends.
                let last = lease.get().wrapping_sub(1);
                let into = heard_ms.wrapping_sub(open_ms).wrapping_add(last) % lease;
                // The judgment that keeps it, then the one that loses it. The first passes the
                // clock's last count only under a lease near that count, and the sum is then still
                // past every reading.
                heard_ms
                    .wrapping_add(last.wrapping_sub(into))
                    .saturating_add(lease.get())
            }
        }
    }
}

#[cfg(test)]
impl LeaseExpiry {
    /// What a test of a machine built under the build's default rule expects of it: the one the
    /// default names. A build that serves zenoh-pico alone holds `once-a-lease` alone.
    pub(crate) fn of_the_build<T>(after_last_receipt: T, once_a_lease: T) -> T {
        match <Self as crate::policy_binding::PolicyValue>::DEFAULT {
            Self::AfterLastReceipt => after_last_receipt,
            Self::OnceALease => once_a_lease,
        }
    }

    /// When a peer last heard at `heard_ms` is lost under the build's default rule, its
    /// transport open at `open_ms` and its lease `lease_ms`: apart from the rule's own
    /// arithmetic, walking from judgment to judgment.
    pub(crate) fn lapse_ms(open_ms: u64, heard_ms: u64, lease_ms: u64) -> u64 {
        let mut judged_ms = open_ms;
        while judged_ms < heard_ms {
            judged_ms += lease_ms;
        }
        Self::of_the_build(heard_ms + 1 + lease_ms, judged_ms + lease_ms)
    }
}

impl Droppable {
    /// Whether a message sent `reliable` under `congestion` may be dropped for want of room.
    /// zenoh reads its reliability too, so a best-effort message is dropped whatever its
    /// congestion control (`commons/zenoh-protocol/src/network/mod.rs` @
    /// `!self.is_reliable() || self.congestion_control() == CongestionControl::Drop`); zenoh-pico
    /// reads the congestion control alone, a blocking message waiting for the transmit lock
    /// whatever its reliability (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`).
    pub const fn drops(self, reliable: bool, congestion: crate::qos::CongestionControl) -> bool {
        let by_congestion = matches!(congestion, crate::qos::CongestionControl::Drop);
        match in_build(self) {
            Self::CongestionControl => by_congestion,
            Self::BestEffortOrDrop => !reliable || by_congestion,
        }
    }
}

impl InitialPushRemote {
    /// Whether a session of role `mode` pushes what it declares to a remote it meets and ends the
    /// push with the `DeclareFinal` of the initial interest, where `peer_hat` says whether the two
    /// meet as the peer hat's two north-bound peers (`crate::extbound::sends_initial_interest_final`),
    /// `None` while the remote's role has not arrived. zenoh-pico's peer pushes to every peer link
    /// it adds without reading the remote's role (`vendor/zenoh-pico/src/transport/manager.c` @
    /// `(void)_z_interest_push_declarations_to_peer(`), a router and a client too, and its client
    /// adds none; zenoh's peer pushes to the north-bound peer alone
    /// (`zenoh/src/net/routing/hat/peer/mod.rs` @ `let do_initial_interest =`).
    pub const fn pushes_to(self, mode: crate::WhatAmI, peer_hat: Option<bool>) -> bool {
        match in_build(self) {
            Self::AnyRole => matches!(mode, crate::WhatAmI::Peer) && peer_hat.is_some(),
            Self::NorthBoundPeer => matches!(peer_hat, Some(true)),
        }
    }
}

impl LivelinessInterestKeyexprs {
    /// Whether the engine of the zenoh-c ABI opens a session under this value, `every_link_shared`
    /// saying whether its `key-wire-form` and the value stated for each of its endpoints are all
    /// `shared`: `ask` always, and `omit` only then, as its faces keep `omit` to links whose
    /// peers name keys short by the dictionary every node holds. The cooperative engine opens
    /// under either value whatever the forms: a link that names keys otherwise reads the peer's
    /// answers named whole.
    pub const fn admitted(self, every_link_shared: bool) -> bool {
        match in_build(self) {
            Self::Ask => true,
            Self::Omit => every_link_shared,
        }
    }
}

/// The value of a bool policy: `on` or `off` as the build states it, or `unstated` when it
/// states none: the policy's declared default, zenoh-pico's own, except where the build lacks the
/// capability whose code the policy turns on and the policy folds to `off`. `None` is a word
/// that is neither, which the generated module refuses to build with.
#[doc(hidden)]
pub const fn policy_bool(stated: Option<&str>, unstated: bool) -> Option<bool> {
    match stated {
        None => Some(unstated),
        Some(text) => on_or_off(text),
    }
}

/// Whether the build allows one value of a policy (`WZ_POLICY_<NAME>_ALLOWS_<VALUE>`): `on`
/// allows it, `off` leaves it out of the policy's domain, and a build that states nothing gets
/// `unstated`, which [`crate::policy_binding::Domain::from_stated`] decides by
/// [`policy_defaults_only`]. `None` is a word that is neither `on` nor `off`.
#[doc(hidden)]
pub const fn policy_allows(stated: Option<&str>, unstated: bool) -> Option<bool> {
    match stated {
        None => Some(unstated),
        Some(text) => on_or_off(text),
    }
}

/// Whether an allowance the build does not state keeps only the build default of its policy, from
/// what the build states as `WZ_POLICY_DOMAINS`: `full` allows every such value, `defaults` keeps
/// the default alone, and a build that states nothing gets `unstated_keeps_default` of its
/// target and of whether anything in it selects a policy (the `policy-selection` feature).
/// `None` is any other word, which the generated module refuses to build with.
#[doc(hidden)]
pub const fn policy_defaults_only(stated: Option<&str>) -> Option<bool> {
    let Some(text) = stated else {
        return Some(unstated_keeps_default(
            cfg!(target_os = "none"),
            cfg!(feature = "policy-selection"),
        ));
    };
    if same(text, "full") {
        Some(false)
    } else if same(text, "defaults") {
        Some(true)
    } else {
        None
    }
}

/// [`policy_defaults_only`] of a policy only the build decides (`binding = "build"`): nothing after
/// the build selects it, on any target and whatever in the build selects other policies, so an
/// allowance the build does not state keeps the default alone, unless `WZ_POLICY_DOMAINS` states
/// `full`. A word that is neither `full` nor `defaults` is refused by the generated module through
/// [`policy_defaults_only`], which reads the same word.
#[doc(hidden)]
pub const fn build_policy_defaults_only(stated: Option<&str>) -> bool {
    match stated {
        Some(text) => !same(text, "full"),
        None => true,
    }
}

/// The rule of an allowance the build does not state: the default alone on a target with no
/// operating system (`no_os`), so an image pays for a second value only where it allows one on
/// purpose, and in a build where nothing selects a policy after it (`!selects`), where a second
/// value could never be reached; every value otherwise. The feature that says `selects` only
/// widens: unified across a graph, one crate's door widens the others' builds and never narrows
/// its own.
const fn unstated_keeps_default(no_os: bool, selects: bool) -> bool {
    no_os || !selects
}

/// The value the build states, found by its word in `choices` and taken from `values` at the
/// same place, or `default`, upstream's behaviour, when it states none. `None` is a word that is
/// none of the choices, which the generated module refuses to build with. The two arrays share
/// their length by type, so every word names a value.
#[doc(hidden)]
pub const fn policy_choice<T: Copy, const N: usize>(
    stated: Option<&str>,
    choices: &[&str; N],
    values: &[T; N],
    default: T,
) -> Option<T> {
    let Some(text) = stated else {
        return Some(default);
    };
    let (mut choices, mut values): (&[&str], &[T]) = (choices, values);
    while let ([choice, choices_tail @ ..], [value, values_tail @ ..]) = (choices, values) {
        if same(text, choice) {
            return Some(*value);
        }
        choices = choices_tail;
        values = values_tail;
    }
    None
}

/// `on` as `true`, `off` as `false`, and any other word as `None`.
const fn on_or_off(text: &str) -> Option<bool> {
    if same(text, "on") {
        Some(true)
    } else if same(text, "off") {
        Some(false)
    } else {
        None
    }
}

/// `a == b` where the language allows it in a constant.
const fn same(a: &str, b: &str) -> bool {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    while let ([x, a_rest @ ..], [y, b_rest @ ..]) = (a, b) {
        if *x != *y {
            return false;
        }
        a = a_rest;
        b = b_rest;
    }
    true
}

/// A select of the generated walk [`SessionPolicy::select_original_values`]: where it lands a policy.
#[cfg(test)]
pub(crate) type Select<P> =
    fn(&mut SessionPolicy, P) -> Result<(), crate::policy_binding::OutsideDomain<P>>;

/// What [`SessionPolicy::select_original_values`] asks of each policy it walks: the value to
/// select of it.
#[cfg(test)]
pub(crate) trait OriginalPick {
    /// The value of `P` to select, where `stated` is whether the build's environment states the
    /// policy (its `STATED`).
    fn pick<P: crate::policy_binding::PolicyValue>(&mut self, stated: bool) -> P;

    /// Selects in `policy`, through `select`, the value [`Self::pick`] gives `P`; `Err` names the
    /// policy where the build's domain does not hold it.
    fn select<P: crate::policy_binding::PolicyValue>(
        &mut self,
        policy: &mut SessionPolicy,
        select: Select<P>,
        stated: bool,
    ) -> Result<(), &'static str> {
        let value = self.pick::<P>(stated);
        select(policy, value).map_err(|_| P::POLICY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy_binding::{Binding, Mutability, PolicyValue, Scope, Wire};

    const CHOICES: [&str; 3] = ["os-default", "on", "off"];
    const VALUES: [u8; 3] = [10, 11, 12];

    #[test]
    fn a_build_that_states_nothing_is_the_declared_default() {
        assert_eq!(policy_bool(None, false), Some(false));
        assert_eq!(policy_bool(None, true), Some(true));
        assert_eq!(policy_choice(None, &CHOICES, &VALUES, 10), Some(10));
        assert_eq!(policy_choice(None, &CHOICES, &VALUES, 12), Some(12));
    }

    #[test]
    fn a_stated_value_is_read_as_the_value_it_names() {
        assert_eq!(policy_bool(Some("on"), false), Some(true));
        assert_eq!(policy_bool(Some("off"), true), Some(false));
        assert_eq!(
            policy_choice(Some("os-default"), &CHOICES, &VALUES, 11),
            Some(10)
        );
        assert_eq!(policy_choice(Some("on"), &CHOICES, &VALUES, 10), Some(11));
        assert_eq!(policy_choice(Some("off"), &CHOICES, &VALUES, 10), Some(12));
    }

    #[test]
    fn a_value_is_matched_whole_not_by_prefix() {
        assert!(!same("on", "one"));
        assert!(!same("one", "on"));
        assert!(same("", ""));
        assert_eq!(policy_choice(Some("of"), &CHOICES, &VALUES, 10), None);
        assert_eq!(policy_choice(Some("offf"), &CHOICES, &VALUES, 10), None);
        assert_eq!(policy_bool(Some("o"), false), None);
    }

    /// A word the policy does not take is no value at all, not upstream's: the generated module
    /// turns the `None` into a build that does not compile.
    #[test]
    fn a_bool_value_that_is_neither_is_no_value() {
        assert_eq!(policy_bool(Some("yes"), false), None);
        assert_eq!(policy_bool(Some(""), true), None);
    }

    #[test]
    fn a_choice_value_that_is_not_a_choice_is_no_value() {
        assert_eq!(
            policy_choice(Some("sometimes"), &CHOICES, &VALUES, 10),
            None
        );
        assert_eq!(policy_choice(Some(""), &CHOICES, &VALUES, 10), None);
        assert_eq!(policy_choice::<u8, 0>(Some("on"), &[], &[], 10), None);
    }

    /// A policy with no choices names no value by any word, and takes its default when the build
    /// states none.
    #[test]
    fn a_policy_with_no_choices_takes_its_default_when_nothing_is_stated() {
        assert_eq!(policy_choice::<u8, 0>(None, &[], &[], 7), Some(7));
    }

    /// Every width is its own two-bit code, in the order of the width, and the widths walked by
    /// the tests are all the declaration states.
    #[test]
    fn each_sn_width_is_its_own_two_bit_code() {
        // Each code 0..=3 is taken by exactly one width.
        for code in 0..=3u8 {
            let owners = SnResolution::WIDTHS
                .iter()
                .filter(|width| width.wire_code() == code)
                .count();
            assert_eq!(owners, 1, "code {code}");
        }
        assert_eq!(SnResolution::Bits8.wire_code(), 0);
        assert_eq!(SnResolution::Bits64.wire_code(), 3);
        assert_eq!(SnResolution::Bits16.id(), "bits-16");
    }

    /// Each width reads back from its two-bit code, and a byte is read by its two low bits
    /// alone, as the field it stands in occupies them.
    #[test]
    fn each_sn_width_reads_back_from_its_two_bit_code() {
        for width in SnResolution::WIDTHS {
            assert_eq!(SnResolution::from_wire_code(width.wire_code()), width);
            assert_eq!(
                SnResolution::from_wire_code(width.wire_code() | 0xFC),
                width,
                "the bits above the field are not read"
            );
        }
    }

    /// Each width reads back from zenoh's spelling of it, and the texts zenoh refuses (the
    /// declaration's own spelling, a bare number, a different case) name no width.
    #[test]
    fn each_sn_width_reads_back_from_zenohs_spelling_and_nothing_else_does() {
        for width in SnResolution::WIDTHS {
            assert_eq!(
                SnResolution::from_zenoh_name(width.zenoh_name()),
                Some(width)
            );
        }
        assert_eq!(SnResolution::Bits16.zenoh_name(), "16bit");
        assert_eq!(SnResolution::Bits32.zenoh_name(), "32bit");
        for refused in ["bits-16", "16", "16BIT", "", "128bit"] {
            assert_eq!(SnResolution::from_zenoh_name(refused), None, "{refused:?}");
        }
    }

    #[test]
    fn the_generated_policy_of_a_build_that_states_nothing_is_the_default() {
        assert_eq!(SessionPolicy::default(), SessionPolicy::from_build());
        assert_eq!(SessionPolicy::defaults(), SessionPolicy::from_build());
    }

    /// Each accessor of the build defaults reads the build's value of its policy: the value type's
    /// `DEFAULT`, a bool policy as the `bool` it converts to.
    #[test]
    fn each_accessor_of_the_build_defaults_reads_the_builds_value() {
        let defaults = SessionPolicy::defaults();
        assert_eq!(defaults.multicast_loopback(), MulticastLoopback::DEFAULT);
        assert_eq!(defaults.sn_resolution(), SnResolution::DEFAULT);
        assert_eq!(defaults.link_tie_order(), LinkTieOrder::DEFAULT);
        assert_eq!(defaults.key_set(), KeySet::DEFAULT);
        assert_eq!(
            defaults.targeted_query(),
            TargetedQuery::DEFAULT.is_on(),
            "a bool policy reads as its value's `bool`"
        );
        assert_eq!(
            defaults.tx_expiry_keeps_session(),
            bool::from(TxExpiryKeepsSession::DEFAULT)
        );
    }

    /// A snapshot holds a byte for each policy whose domain is wider than one value and none for
    /// the rest, so a build that fixes every policy (a target with no operating system that
    /// widens none) carries a snapshot of no byte.
    #[test]
    fn a_snapshot_holds_a_byte_only_for_a_policy_with_more_than_one_value() {
        // Counted over every policy the declaration states, so a policy added is counted with
        // the others and no list here is kept by hand.
        let held: usize = POLICIES
            .iter()
            .map(|policy| usize::from(policy.domain().iter().count() > 1))
            .sum();
        assert_eq!(core::mem::size_of::<SessionPolicy>(), held);
        assert_eq!(KeySet::HELD, KeySet::DOMAIN.held());
    }

    /// The accessors are `const`, so a constant can still be computed from a snapshot.
    #[test]
    fn an_accessor_is_read_in_a_constant() {
        const ORDER: LinkTieOrder = SessionPolicy::defaults().link_tie_order();
        const TARGETED: bool = SessionPolicy::defaults().targeted_query();
        assert_eq!(ORDER, LinkTieOrder::DEFAULT);
        assert_eq!(TARGETED, TargetedQuery::DEFAULT.is_on());
    }

    /// A value the build's domain holds is selected and read back; one it leaves out is refused
    /// with the value, and the snapshot keeps what it held. Every value is tried, so whichever
    /// `WZ_POLICY_*_ALLOWS_*` the test build states, each answer is the domain's.
    #[test]
    fn select_takes_a_value_inside_the_domain_and_refuses_one_outside() {
        for &order in <LinkTieOrder as PolicyValue>::ALL {
            let mut policy = SessionPolicy::defaults();
            let selected = policy.select_link_tie_order(order);
            if LinkTieOrder::DOMAIN.contains(order) {
                assert_eq!(selected, Ok(()), "{}", order.id());
                if !LinkTieOrder::DOMAIN.is_singleton() {
                    assert_eq!(policy.link_tie_order(), order, "{}", order.id());
                }
            } else {
                assert_eq!(
                    selected,
                    Err(crate::policy_binding::OutsideDomain { value: order })
                );
                assert_eq!(
                    policy,
                    SessionPolicy::defaults(),
                    "a refusal changes nothing"
                );
            }
        }
        for &value in <TargetedQuery as PolicyValue>::ALL {
            let mut policy = SessionPolicy::defaults();
            let selected = policy.select_targeted_query(value);
            assert_eq!(selected.is_ok(), TargetedQuery::DOMAIN.contains(value));
            if selected.is_ok() && !TargetedQuery::DOMAIN.is_singleton() {
                assert_eq!(policy.targeted_query(), value.is_on());
            }
        }
    }

    /// Two snapshots differ only in what was selected into them: selecting one policy leaves
    /// every other at its build default.
    #[test]
    fn selecting_one_policy_leaves_the_others_at_their_build_default() {
        let mut policy = SessionPolicy::defaults();
        let other = match CrossingLinks::DEFAULT {
            CrossingLinks::TieByZid => CrossingLinks::KeepEach,
            CrossingLinks::KeepEach => CrossingLinks::TieByZid,
        };
        if policy.select_crossing_links(other).is_err() || CrossingLinks::DOMAIN.is_singleton() {
            // The build allows one value: there is no other to select.
            return;
        }
        assert_eq!(policy.crossing_links(), other);
        assert_ne!(policy, SessionPolicy::defaults());
        assert_eq!(policy.sn_resolution(), SnResolution::DEFAULT);
        assert_eq!(policy.multicast_loopback(), MulticastLoopback::DEFAULT);
    }

    /// An allowance the build does not name takes what the domain rule gives it; one the build
    /// states wins over that rule either way, so an image may widen a domain on purpose.
    #[test]
    fn a_value_the_build_does_not_name_takes_the_domain_rule() {
        assert_eq!(policy_allows(None, true), Some(true));
        assert_eq!(policy_allows(None, false), Some(false));
        assert_eq!(policy_allows(Some("on"), false), Some(true));
        assert_eq!(policy_allows(Some("on"), true), Some(true));
        assert_eq!(policy_allows(Some("off"), true), Some(false));
        assert_eq!(policy_allows(Some("off"), false), Some(false));
    }

    #[test]
    fn an_allowance_that_is_neither_on_nor_off_is_no_value() {
        assert_eq!(policy_allows(Some("y"), true), None);
        assert_eq!(policy_allows(Some("y"), false), None);
    }

    /// `WZ_POLICY_DOMAINS` forces either rule, and a build that states nothing gets the rule of
    /// its target and of its `policy-selection`, which this crate's tests always name.
    #[test]
    fn the_domain_rule_is_stated_or_the_targets() {
        assert_eq!(policy_defaults_only(Some("full")), Some(false));
        assert_eq!(policy_defaults_only(Some("defaults")), Some(true));
        assert_eq!(policy_defaults_only(None), Some(cfg!(target_os = "none")));
    }

    /// An unstated allowance keeps the default alone on a target with no operating system and in
    /// a build where nothing selects a policy, and allows its value only where both are false.
    #[test]
    fn an_unstated_allowance_keeps_the_default_where_no_stage_selects_a_policy() {
        assert!(!unstated_keeps_default(false, true));
        assert!(unstated_keeps_default(true, true));
        assert!(unstated_keeps_default(false, false));
        assert!(unstated_keeps_default(true, false));
    }

    /// A policy only the build decides keeps its default alone wherever nothing states `full`,
    /// whatever the target and the build's `policy-selection`, which this crate's tests name.
    /// Turned red by a rule that reads the target or the feature for it, as the other policies'.
    #[test]
    fn a_policy_only_the_build_decides_keeps_its_default_unless_full() {
        assert!(build_policy_defaults_only(None));
        assert!(build_policy_defaults_only(Some("defaults")));
        assert!(!build_policy_defaults_only(Some("full")));
    }

    #[test]
    fn a_domain_rule_that_is_neither_is_no_value() {
        assert_eq!(policy_defaults_only(Some("all")), None);
        assert_eq!(policy_defaults_only(Some("default")), None);
    }

    /// The value types agree with the fields of `SessionPolicy` in whatever build the test runs:
    /// the default of each is the build's value, and the build's domain holds it.
    #[test]
    fn each_policy_value_type_defaults_to_the_builds_value_inside_its_domain() {
        let build = SessionPolicy::from_build();
        assert_eq!(
            bool::from(TxNoProgressDeadline::DEFAULT),
            build.tx_no_progress_deadline()
        );
        assert_eq!(MulticastLoopback::DEFAULT, build.multicast_loopback());
        assert_eq!(SnResolution::DEFAULT, build.sn_resolution());
        assert!(TxNoProgressDeadline::DOMAIN.contains(TxNoProgressDeadline::DEFAULT));
        assert!(MulticastLoopback::DOMAIN.contains(MulticastLoopback::DEFAULT));
        assert_eq!(
            TxNoProgressDeadline::default(),
            TxNoProgressDeadline::DEFAULT
        );
        assert_eq!(MulticastLoopback::default(), MulticastLoopback::DEFAULT);
    }

    #[test]
    fn a_bool_policy_value_converts_to_and_from_its_field() {
        assert_eq!(TxNoProgressDeadline::from(true), TxNoProgressDeadline::On);
        assert_eq!(TxNoProgressDeadline::from(false), TxNoProgressDeadline::Off);
        assert!(bool::from(TxNoProgressDeadline::On));
        assert!(!bool::from(TxNoProgressDeadline::Off));
        assert_eq!(TxNoProgressDeadline::On.id(), "on");
        assert_eq!(
            <TxNoProgressDeadline as PolicyValue>::IDS,
            &["off", "on"][..]
        );
    }

    /// Where each policy is bound is the declaration's, carried into its value type.
    #[test]
    fn a_policy_value_type_carries_where_its_policy_is_bound() {
        assert_eq!(MulticastLoopback::POLICY, "multicast-loopback");
        assert_eq!(MulticastLoopback::SCOPE, Scope::Link);
        assert_eq!(MulticastLoopback::BINDING, Binding::Open);
        assert_eq!(MulticastLoopback::MUTABILITY, Mutability::Fixed);
        assert_eq!(MulticastLoopback::WIRE, Wire::None);
        assert_eq!(MulticastLoopback::BOUNDARY, None);
        assert_eq!(DeclarationSyncPacing::MUTABILITY, Mutability::Quiescent);
        assert_eq!(
            DeclarationSyncPacing::BOUNDARY,
            Some("the start of the next replay of declarations")
        );
        assert_eq!(
            <MulticastLoopback as PolicyValue>::ALL,
            &[
                MulticastLoopback::OsDefault,
                MulticastLoopback::On,
                MulticastLoopback::Off
            ][..]
        );
    }
    /// A policy that turns on what a capability's code does admits `on` only in a build that
    /// carries that code (the session core's `carries-<capability>`), and there exactly where the
    /// domain the build states admits it (`STATED_DOMAIN`, generated beside the policy); `off`,
    /// which runs none of that code, is the whole domain of a build without it, which has no row of the policy in
    /// `POLICIES` either. A policy the tokio engine runs one way is that value alone in a build of
    /// that engine, whatever it carries. Turned red by a row kept where the build does not carry the
    /// policy (a `POLICIES` row without its `cfg`), by a domain that reads no carrier (the default
    /// build, which states every value and carries none), that leaves `on` out of a build that
    /// carries it (the build with every `carries-*`), or that reads no engine (the build with every
    /// feature).
    #[test]
    fn a_capabilitys_policy_admits_on_only_where_the_build_carries_it() {
        macro_rules! carried {
            ($policy:ident, $feature:literal) => {{
                let carried = cfg!(feature = $feature);
                assert_eq!(
                    $policy::DOMAIN.contains($policy::On),
                    carried && $policy::STATED_DOMAIN.contains($policy::On),
                    "{}: on is admitted exactly where the build carries it",
                    $feature
                );
                assert_eq!(
                    $policy::DOMAIN.contains($policy::Off),
                    !carried || $policy::STATED_DOMAIN.contains($policy::Off),
                    "{}: off is the whole domain where the build does not carry it",
                    $feature
                );
                assert_eq!(
                    POLICIES
                        .iter()
                        .any(|entry| entry.id() == <$policy as PolicyValue>::POLICY),
                    carried,
                    "{}: a reader that names the policy by its id finds it exactly where the \
                     build carries it",
                    $feature
                );
            }};
        }
        carried!(MulticastDeclarations, "carries-multicast-declarations");
        carried!(LocalSubscriber, "carries-local-subscriber");
        carried!(LocalQueryable, "carries-local-queryable");
        carried!(AdvancedSourceRetention, "carries-advanced-source-retention");
        carried!(AdvancedNodeClock, "carries-advanced-node-clock");
        carried!(AdvancedTimeGrammar, "carries-advanced-time-grammar");
        carried!(ScoutGroupSocket, "carries-scout-group-socket");
        carried!(ScoutRxVerdicts, "carries-scout-rx-verdicts");
        carried!(ScoutWildcardAsk, "carries-scout-wildcard-ask");
        carried!(ScoutingExtReadPast, "carries-scouting-ext-read-past");
        carried!(TxFragmentCredit, "carries-tx-fragment-credit");
        carried!(TxHeldWait, "carries-tx-held-wait");
        carried!(DialAddressReader, "carries-dial-address-reader");
        carried!(HandshakeSieve, "carries-handshake-sieve");
        carried!(ClientConnectHoldsEndpoint, "carries-connect-holds-endpoint");
        carried!(ListenInBackground, "carries-listen-in-background");
        carried!(AcceptPendingClose, "carries-accept-pending-close");
        carried!(ConcurrentReads, "carries-concurrent-reads");
        carried!(InterestFuture, "carries-interest-future");
        carried!(InterestAnswer, "carries-interest-answer");
        carried!(QueryRepliesWithFinal, "carries-query-replies-with-final");
        carried!(ReassemblyRouter, "carries-reassembly-router");
        carried!(MulticastSendHold, "carries-multicast-send-hold");
        carried!(GroupTxCoalesce, "carries-group-tx-coalesce");
        carried!(LinkAdmission, "carries-link-admission");
        carried!(HandshakeRegions, "carries-handshake-regions");
        carried!(ExtBodyRules, "carries-ext-body-rules");
        carried!(TlsMaterialAtLink, "carries-tls-material-at-link");
        carried!(TlsEmptyRootsRefused, "carries-tls-empty-roots-refused");
        carried!(CloseTellsPeers, "carries-close-tells-peers");
        carried!(
            InitialFinalEveryPeerLink,
            "carries-initial-final-every-peer-link"
        );
        carried!(EntityLinkRestriction, "carries-switch-doors");
        // A choice whose first value runs none of its capability's code.
        macro_rules! carried_choice {
            ($policy:ident, $feature:literal, $first:ident, $carried:ident) => {{
                let carried = cfg!(feature = $feature);
                let id = <$policy as PolicyValue>::POLICY;
                assert_eq!(
                    $policy::DOMAIN.contains($policy::$carried),
                    carried && $policy::STATED_DOMAIN.contains($policy::$carried),
                    "{}: the value {} carries is admitted exactly where the build carries it",
                    id,
                    $feature
                );
                assert_eq!(
                    $policy::DOMAIN.contains($policy::$first),
                    !carried || $policy::STATED_DOMAIN.contains($policy::$first),
                    "{}: the first value is the whole domain where the build does not carry {}",
                    id,
                    $feature
                );
                assert_eq!(
                    POLICIES.iter().any(|entry| entry.id() == id),
                    carried,
                    "{}: a reader that names the policy by its id finds it exactly where the \
                     build carries {}",
                    id,
                    $feature
                );
            }};
        }
        carried_choice!(LinkTakeover, "carries-link-takeover", KeepHeld, Package);
        carried_choice!(
            MulticastLoopback,
            "carries-multicast-loopback",
            OsDefault,
            On
        );
        carried_choice!(
            MulticastLoopback,
            "carries-multicast-loopback",
            OsDefault,
            Off
        );
        macro_rules! zenoh_rule {
            ($policy:ident, $first:ident, $carried:ident) => {
                carried_choice!($policy, "carries-zenoh-session-rules", $first, $carried)
            };
        }
        zenoh_rule!(JoinSnResolution, Own, Default);
        zenoh_rule!(OpenInitialSn, Zero, ZidHash);
        zenoh_rule!(LinkLease, DiallerAdopts, Peers);
        zenoh_rule!(Droppable, CongestionControl, BestEffortOrDrop);
        zenoh_rule!(FragmentFirstAfterGap, Drop, Restart);
        zenoh_rule!(StaleSnChain, End, Keep);
        zenoh_rule!(ReplyExtChain, Refuse, ReadPast);
        zenoh_rule!(ReplyErrQos, DataBlock, Query);
        zenoh_rule!(UnwritableReply, Refuse, AnswerErr);
        zenoh_rule!(RequestTarget, Carry, Omit);
        zenoh_rule!(ConsolidationNumbering, NoneAtZero, AutoAtZero);
        zenoh_rule!(LivelinessInterestQos, Omit, Carry);
        zenoh_rule!(InitialPushRemote, AnyRole, NorthBoundPeer);
    }

    /// A session's query form is its `request-target` and its `consolidation-numbering`: the
    /// default carries the asker's target as its policy's default says, and numbers `none` 0;
    /// zenoh's numbers the default 0 where the build carries the capability. Turned red by a form
    /// that reads another policy, or a default that numbers as zenoh.
    #[test]
    fn a_query_form_is_the_target_and_numbering_its_policy_states() {
        let defaults = SessionPolicy::defaults();
        assert_eq!(QueryForm::of(&defaults).target, defaults.request_target());
        assert_eq!(
            QueryForm::of(&defaults).numbering,
            defaults.consolidation_numbering()
        );
        assert_eq!(QueryForm::of(&defaults), QueryForm::DEFAULT);
        assert_eq!(
            QueryForm::DEFAULT.carries_target(),
            RequestTarget::DEFAULT == RequestTarget::Carry
        );
        if !ConsolidationNumbering::STATED {
            assert_eq!(
                QueryForm::DEFAULT.numbering,
                ConsolidationNumbering::NoneAtZero,
                "zenoh-pico's numbers none 0"
            );
        }
        if RequestTarget::DOMAIN.contains(RequestTarget::Omit) {
            let mut policy = SessionPolicy::defaults();
            policy
                .select_request_target(RequestTarget::Omit)
                .expect("inside the domain");
            assert!(!QueryForm::of(&policy).carries_target());
        }
        if ConsolidationNumbering::DOMAIN.contains(ConsolidationNumbering::AutoAtZero) {
            let mut policy = SessionPolicy::defaults();
            policy
                .select_consolidation_numbering(ConsolidationNumbering::AutoAtZero)
                .expect("inside the domain");
            assert_eq!(
                QueryForm::of(&policy).numbering,
                ConsolidationNumbering::AutoAtZero
            );
        }
    }

    /// A session's interest form is its `liveliness-interest-keyexprs` and its
    /// `liveliness-interest-qos`: zenoh-pico's writes no QoS extension, zenoh's carries it where the
    /// build carries the capability. Turned red by a form that reads another policy, or a default
    /// that carries the extension.
    #[test]
    fn an_interest_form_is_the_keyexprs_and_qos_its_policy_states() {
        let defaults = SessionPolicy::defaults();
        let form = InterestForm::of(&defaults);
        assert_eq!(form.keyexprs, defaults.liveliness_interest_keyexprs());
        assert_eq!(form.qos, defaults.liveliness_interest_qos());
        if !LivelinessInterestQos::STATED {
            assert_eq!(form.qos, InterestForm::DEFAULT.qos);
            assert_eq!(
                InterestForm::DEFAULT.qos,
                LivelinessInterestQos::Omit,
                "zenoh-pico's"
            );
        }
        if LivelinessInterestQos::DOMAIN.contains(LivelinessInterestQos::Carry) {
            let mut policy = SessionPolicy::defaults();
            policy
                .select_liveliness_interest_qos(LivelinessInterestQos::Carry)
                .expect("inside the domain");
            assert_eq!(InterestForm::of(&policy).qos, LivelinessInterestQos::Carry);
        }
    }

    /// Under `congestion-control` only a message whose congestion control is `Drop` may be
    /// dropped, whatever its reliability; under `best-effort-or-drop` a best-effort one may be too.
    /// A reliable message that blocks is dropped under neither. A value the build's domain leaves
    /// out is read as the build's. Turned red by a `Droppable::drops` that reads the reliability
    /// under `congestion-control`, or ignores it under the other.
    #[test]
    fn a_message_may_be_dropped_as_the_droppable_policy_reads_it() {
        use crate::qos::CongestionControl::{Block, BlockFirst, Drop};
        for (reliable, congestion, by_congestion, by_either) in [
            (false, Block, false, true),
            (false, BlockFirst, false, true),
            (false, Drop, true, true),
            (true, Block, false, false),
            (true, BlockFirst, false, false),
            (true, Drop, true, true),
        ] {
            let column = |policy| match crate::policy_binding::in_build(policy) {
                Droppable::CongestionControl => by_congestion,
                Droppable::BestEffortOrDrop => by_either,
            };
            for policy in [Droppable::CongestionControl, Droppable::BestEffortOrDrop] {
                assert_eq!(
                    policy.drops(reliable, congestion),
                    column(policy),
                    "{policy:?}, reliable {reliable}, {congestion:?}"
                );
            }
        }
    }

    /// Under `any-role` a peer pushes to every remote whose role arrived, a router and a client
    /// too; under `north-bound-peer` to the peer it meets as the peer hat's alone. A client and a
    /// router push to none under either, nor does a peer whose remote's role has not arrived. A
    /// value the build's domain leaves out is read as the build's. Turned red by an `InitialPushRemote::pushes_to` that reads the remote's role under
    /// `any-role`, or pushes from a session that is no peer.
    #[test]
    fn a_push_reaches_the_remotes_the_initial_push_remote_policy_names() {
        use crate::WhatAmI::{Client, Peer, Router};
        for (mode, peer_hat, by_any_role, by_north_bound_peer) in [
            (Peer, Some(true), true, true),
            (Peer, Some(false), true, false),
            (Peer, None, false, false),
            (Client, Some(false), false, false),
            (Client, None, false, false),
            (Router, Some(false), false, false),
        ] {
            let column = |policy| match crate::policy_binding::in_build(policy) {
                InitialPushRemote::AnyRole => by_any_role,
                InitialPushRemote::NorthBoundPeer => by_north_bound_peer,
            };
            for policy in [
                InitialPushRemote::AnyRole,
                InitialPushRemote::NorthBoundPeer,
            ] {
                assert_eq!(
                    policy.pushes_to(mode, peer_hat),
                    column(policy),
                    "{policy:?}, {mode:?} meeting {peer_hat:?}"
                );
            }
        }
    }

    /// An ABI that stands in for an original opens its sessions at that original's own value of a
    /// policy (its `original_default` in deploy/wz-config.toml) where the build's environment states
    /// none and the build's domain holds it, and at the build default otherwise; every other policy
    /// is the build's. zenoh-pico's acceptor keeps what it negotiated (`fixed`, the default),
    /// zenoh's and zenoh-c's seal it into the cookie (`stateless`). The leg with
    /// `policy-selection` holds both values, so zenoh's value is read there; the default build
    /// keeps the default alone. Turned
    /// red by an `of_original` that ignores its original, or opens at a value outside the domain.
    #[test]
    fn a_session_of_an_original_opens_at_that_originals_own_values() {
        assert_eq!(
            original_default("handshake-cookie", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("handshake-cookie", Original::Zenoh),
            Some("stateless")
        );
        assert_eq!(
            original_default("handshake-cookie", Original::ZenohC),
            Some("stateless")
        );
        assert_eq!(
            original_default("tx-expiry-keeps-session", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("tx-expiry-keeps-session", Original::Zenoh),
            Some("off")
        );
        // zenoh reads each link of a transport on a task of its own, and zenoh-pico runs one read
        // task a session.
        assert_eq!(
            original_default("concurrent-reads", Original::ZenohC),
            Some("on")
        );
        assert_eq!(
            original_default("concurrent-reads", Original::Zenoh),
            Some("on")
        );
        assert_eq!(
            original_default("concurrent-reads", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("tls-material-at-link", Original::Zenoh),
            Some("on")
        );
        // zenoh-c's open is zenoh's, which reads a TLS link's files as it makes the link.
        assert_eq!(
            original_default("tls-material-at-link", Original::ZenohC),
            Some("on")
        );
        assert_eq!(
            original_default("tls-material-at-link", Original::ZenohPico),
            None
        );
        // zenoh-pico's Mbed TLS makes nothing of roots that hold no certificate; zenoh's dial,
        // and zenoh-c's, which is zenoh's, verifies against the public authorities alone.
        assert_eq!(
            original_default("tls-empty-roots-refused", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("tls-empty-roots-refused", Original::Zenoh),
            Some("off")
        );
        assert_eq!(
            original_default("tls-empty-roots-refused", Original::ZenohC),
            Some("off")
        );
        // zenoh-pico's client opens again after a loss, scouting as its open did; zenoh's dials
        // only the endpoints its config connects to, and zenoh-c's open is zenoh's.
        assert_eq!(
            original_default("lookup-after-loss", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("lookup-after-loss", Original::Zenoh),
            Some("off")
        );
        assert_eq!(
            original_default("lookup-after-loss", Original::ZenohC),
            Some("off")
        );
        // zenoh-pico lets a get's held replies go unread when its deadline passes; zenoh hands
        // them before the timeout, and zenoh-c's get is zenoh's.
        assert_eq!(
            original_default("held-replies-at-deadline", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("held-replies-at-deadline", Original::Zenoh),
            Some("deliver")
        );
        assert_eq!(
            original_default("held-replies-at-deadline", Original::ZenohC),
            Some("deliver")
        );
        // zenoh-pico sends a key's declaration whenever its program declares the key; zenoh counts
        // one more holder and sends nothing, and zenoh-c's declaration is zenoh's.
        assert_eq!(
            original_default("redeclared-key-announce", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("redeclared-key-announce", Original::Zenoh),
            Some("once")
        );
        assert_eq!(
            original_default("redeclared-key-announce", Original::ZenohC),
            Some("once")
        );
        // zenoh-pico writes the initial interest's id on what it pushes to a peer; zenoh's peer
        // writes none, and zenoh-c's push is zenoh's.
        assert_eq!(
            original_default("initial-push-interest-id", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("initial-push-interest-id", Original::Zenoh),
            Some("none")
        );
        assert_eq!(
            original_default("initial-push-interest-id", Original::ZenohC),
            Some("none")
        );
        // zenoh-pico's Err names no key; zenoh's names the query's, and zenoh-c's is zenoh's.
        assert_eq!(original_default("reply-err-key", Original::ZenohPico), None);
        assert_eq!(
            original_default("reply-err-key", Original::Zenoh),
            Some("query-key")
        );
        assert_eq!(
            original_default("reply-err-key", Original::ZenohC),
            Some("query-key")
        );
        // zenoh-pico's Join states the width it runs at; zenoh's the default whatever its width,
        // and zenoh-c's group is zenoh's.
        assert_eq!(
            original_default("join-sn-resolution", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("join-sn-resolution", Original::Zenoh),
            Some("default")
        );
        assert_eq!(
            original_default("join-sn-resolution", Original::ZenohC),
            Some("default")
        );
        // zenoh-pico's dialler adopts the smaller lease and its acceptor keeps its own; zenoh holds
        // each peer for the lease it advertised, and zenoh-c's links are zenoh's.
        assert_eq!(original_default("link-lease", Original::ZenohPico), None);
        assert_eq!(
            original_default("link-lease", Original::Zenoh),
            Some("peers")
        );
        assert_eq!(
            original_default("link-lease", Original::ZenohC),
            Some("peers")
        );
        // zenoh-pico drops by the congestion control alone; zenoh a best-effort message too, and
        // zenoh-c sends through zenoh's queue.
        assert_eq!(original_default("droppable", Original::ZenohPico), None);
        assert_eq!(
            original_default("droppable", Original::Zenoh),
            Some("best-effort-or-drop")
        );
        assert_eq!(
            original_default("droppable", Original::ZenohC),
            Some("best-effort-or-drop")
        );
        // zenoh-pico pushes to every peer link it adds; zenoh's peer to a north-bound peer alone,
        // and zenoh-c opens zenoh's.
        assert_eq!(
            original_default("initial-push-remote", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("initial-push-remote", Original::Zenoh),
            Some("north-bound-peer")
        );
        assert_eq!(
            original_default("initial-push-remote", Original::ZenohC),
            Some("north-bound-peer")
        );
        // zenoh-pico drops a First after a gap with the open message; zenoh restarts on it, and
        // zenoh-c opens zenoh's.
        assert_eq!(
            original_default("fragment-first-after-gap", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("fragment-first-after-gap", Original::Zenoh),
            Some("restart")
        );
        assert_eq!(
            original_default("fragment-first-after-gap", Original::ZenohC),
            Some("restart")
        );
        // zenoh-pico ends the message being rejoined on a stale Frame or Fragment; zenoh keeps it,
        // and zenoh-c opens zenoh's.
        assert_eq!(
            original_default("stale-sn-chain", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("stale-sn-chain", Original::Zenoh),
            Some("keep")
        );
        assert_eq!(
            original_default("stale-sn-chain", Original::ZenohC),
            Some("keep")
        );
        // zenoh-pico refuses a Reply for any extension it carries; zenoh only for a mandatory one,
        // and zenoh-c opens zenoh's.
        assert_eq!(
            original_default("reply-ext-chain", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("reply-ext-chain", Original::Zenoh),
            Some("read-past")
        );
        assert_eq!(
            original_default("reply-ext-chain", Original::ZenohC),
            Some("read-past")
        );
        // zenoh-pico sets SO_KEEPALIVE on its TCP sockets; zenoh leaves the system's setting, and
        // zenoh-c opens zenoh's links.
        assert_eq!(original_default("tcp-keepalive", Original::ZenohPico), None);
        assert_eq!(
            original_default("tcp-keepalive", Original::Zenoh),
            Some("os-default")
        );
        assert_eq!(
            original_default("tcp-keepalive", Original::ZenohC),
            Some("os-default")
        );
        // zenoh-pico's client writes a Close on a link it lets go of; zenoh writes nothing, and
        // zenoh-c's session is zenoh's.
        assert_eq!(original_default("loss-close", Original::ZenohPico), None);
        assert_eq!(
            original_default("loss-close", Original::Zenoh),
            Some("never")
        );
        assert_eq!(
            original_default("loss-close", Original::ZenohC),
            Some("never")
        );
        // zenoh-pico paces a lost session's dial by its mode; zenoh dials at once and backs off,
        // and zenoh-c's session is zenoh's.
        assert_eq!(original_default("reconnect", Original::ZenohPico), None);
        assert_eq!(
            original_default("reconnect", Original::Zenoh),
            Some("immediate-backoff")
        );
        assert_eq!(
            original_default("reconnect", Original::ZenohC),
            Some("immediate-backoff")
        );
        // zenoh-pico's Open announces 0; zenoh's a hash of the two zids, and zenoh-c opens zenoh's.
        assert_eq!(
            original_default("open-initial-sn", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("open-initial-sn", Original::Zenoh),
            Some("zid-hash")
        );
        assert_eq!(
            original_default("open-initial-sn", Original::ZenohC),
            Some("zid-hash")
        );
        // zenoh-pico sends an Err at a QoS of its own; zenoh at the query's, and zenoh-c's Err is
        // zenoh's.
        assert_eq!(original_default("reply-err-qos", Original::ZenohPico), None);
        assert_eq!(
            original_default("reply-err-qos", Original::Zenoh),
            Some("query")
        );
        assert_eq!(
            original_default("reply-err-qos", Original::ZenohC),
            Some("query")
        );
        // zenoh-pico fails a reply it cannot write to its replier; zenoh's and zenoh-c's get an Err.
        assert_eq!(
            original_default("unwritable-reply", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("unwritable-reply", Original::Zenoh),
            Some("answer-err")
        );
        assert_eq!(
            original_default("unwritable-reply", Original::ZenohC),
            Some("answer-err")
        );
        // zenoh-pico's accept task closes a connection it has no room for unread; zenoh writes a
        // Close that says why, and zenoh-c's listener is zenoh's.
        assert_eq!(original_default("link-refusal", Original::ZenohPico), None);
        assert_eq!(
            original_default("link-refusal", Original::Zenoh),
            Some("close-with-reason")
        );
        // zenoh-pico lets go of a link whose handshake failed with no Close; zenoh sends one.
        assert_eq!(
            original_default("establishment-failure", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("establishment-failure", Original::Zenoh),
            Some("close-with-reason")
        );
        assert_eq!(
            original_default("establishment-failure", Original::ZenohC),
            Some("close-with-reason")
        );
        // zenoh-pico's listen has no link for a group that names no interface; zenoh's joins it.
        assert_eq!(
            original_default("multicast-link-requires-iface", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("multicast-link-requires-iface", Original::Zenoh),
            Some("off")
        );
        assert_eq!(
            original_default("multicast-link-requires-iface", Original::ZenohC),
            Some("off")
        );
        assert_eq!(
            original_default("crossing-links", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("crossing-links", Original::Zenoh),
            Some("tie-by-zid")
        );
        // zenoh's transmit task takes a group's batch once nothing more was written; zenoh-pico
        // writes it at each message outside a window, the default, and the zenoh-c ABI carries no
        // capability that coalesces.
        assert_eq!(
            original_default("group-tx-coalesce", Original::Zenoh),
            Some("on")
        );
        assert_eq!(
            original_default("group-tx-coalesce", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("group-tx-coalesce", Original::ZenohC),
            None
        );
        // zenoh-pico's peers share one transmit lock, so a droppable put that finds it held is
        // dropped for every face; zenoh queues it on each transport's own queue.
        assert_eq!(
            original_default("held-publish-drop", Original::ZenohPico),
            None
        );
        assert_eq!(
            original_default("held-publish-drop", Original::Zenoh),
            Some("held-faces")
        );
        assert_eq!(
            original_default("link-refusal", Original::ZenohC),
            Some("close-with-reason")
        );
        assert_eq!(
            original_default("no-such-policy", Original::ZenohPico),
            None
        );
        let holds = HandshakeCookie::DOMAIN.contains(HandshakeCookie::Stateless);
        let unstated = !HandshakeCookie::STATED;
        if cfg!(feature = "policy-selection") {
            assert!(holds, "CONTROL: a build that selects holds every value");
        }
        for (original, own) in [
            (Original::Zenoh, HandshakeCookie::Stateless),
            (Original::ZenohC, HandshakeCookie::Stateless),
            (Original::ZenohPico, HandshakeCookie::Unchecked),
        ] {
            let opened = SessionPolicy::of_original(original);
            let value = if unstated && HandshakeCookie::DOMAIN.contains(own) {
                own
            } else {
                HandshakeCookie::DEFAULT
            };
            assert_eq!(opened.handshake_cookie(), value, "{}", original.id());
            let keeps = if original != Original::ZenohPico
                && !TxExpiryKeepsSession::STATED
                && TxExpiryKeepsSession::DOMAIN.contains(TxExpiryKeepsSession::Off)
            {
                TxExpiryKeepsSession::Off
            } else {
                TxExpiryKeepsSession::DEFAULT
            };
            assert_eq!(
                TxExpiryKeepsSession::from(opened.tx_expiry_keeps_session()),
                keeps,
                "{}: an expiry keeps the session as the original's does",
                original.id()
            );
            // Every policy the table gives an original's own value, each at that value where the
            // build states none and its domain holds it, walked from the declaration's rows: a leg
            // with `policy-selection` opens zenoh's and zenoh-c's sessions with their local and
            // interest values on.
            let mut pick = OwnOrBuild {
                original,
                walked: std::vec::Vec::new(),
            };
            let mut build = SessionPolicy::defaults();
            build
                .select_original_values(&mut pick)
                .expect("inside the domain");
            assert_eq!(
                opened,
                build,
                "{}: every other policy is the build's",
                original.id()
            );
            // A policy the table gives an original's own value that the walk does not select
            // would read as `of_original` dropping it.
            for (policy, of, _) in ORIGINAL_DEFAULTS {
                assert!(
                    pick.walked.contains(policy),
                    "{policy} of {}: an original's value the walk does not select",
                    of.id()
                );
            }
        }
    }

    /// The pick of `a_session_of_an_original_opens_at_that_originals_own_values`: each policy at
    /// [`own_or_build`]'s value, and each one walked named.
    struct OwnOrBuild {
        original: Original,
        walked: std::vec::Vec<&'static str>,
    }

    impl OriginalPick for OwnOrBuild {
        fn pick<P: PolicyValue>(&mut self, stated: bool) -> P {
            self.walked.push(P::POLICY);
            own_or_build(self.original, stated)
        }
    }

    /// The value of `P` a session of `original` opens at, as the generated table states it: the
    /// original's own value where the build's environment states none (`stated`, the policy's
    /// `STATED`) and the build's domain holds it, else the build default.
    fn own_or_build<P: PolicyValue>(original: Original, stated: bool) -> P {
        let own = original_default(P::POLICY, original)
            .and_then(|id| P::IDS.iter().position(|each| *each == id))
            .and_then(|at| P::ALL.get(at).copied())
            .unwrap_or(P::DEFAULT);
        if !stated && P::DOMAIN.contains(own) {
            own
        } else {
            P::DEFAULT
        }
    }

    /// A build that serves the ABI standing in for an original (`original-<original>`) holds that
    /// original's own value of each policy it gives one, and opens its sessions at it, where the
    /// build states neither the policy nor the value's allowance, though its domains keep only the
    /// defaults: the leg with those features and `WZ_POLICY_DOMAINS=defaults` reads it where nothing
    /// else holds the value, a carried policy where the build carries it. Turned red by a domain
    /// that leaves the kept value out (`Domain::keeping`): a build of the pico ABI that keeps only
    /// its defaults would open at zenoh's `off` and `stateless`, not zenoh-pico's `on` and `fixed`.
    #[test]
    fn a_build_that_serves_an_original_holds_its_own_values_in_a_domain_of_the_defaults() {
        let pico = Original::ZenohPico;
        if cfg!(feature = "original-zenoh-pico") {
            if !TxExpiryKeepsSession::STATED && !TxExpiryKeepsSession::own_allowance_stated(pico) {
                assert!(TxExpiryKeepsSession::DOMAIN.contains(TxExpiryKeepsSession::On));
                assert!(SessionPolicy::of_original(pico).tx_expiry_keeps_session());
            }
            if !HandshakeCookie::STATED && !HandshakeCookie::own_allowance_stated(pico) {
                assert!(HandshakeCookie::DOMAIN.contains(HandshakeCookie::Unchecked));
                assert_eq!(
                    SessionPolicy::of_original(pico).handshake_cookie(),
                    HandshakeCookie::Unchecked
                );
            }
            if !AggregateFilterMatch::STATED && !AggregateFilterMatch::own_allowance_stated(pico) {
                assert!(AggregateFilterMatch::DOMAIN.contains(AggregateFilterMatch::Equals));
                assert_eq!(
                    SessionPolicy::of_original(pico).aggregate_filter_match(),
                    AggregateFilterMatch::Equals
                );
            }
            if !RedeclaredKeyAnnounce::STATED && !RedeclaredKeyAnnounce::own_allowance_stated(pico)
            {
                assert!(RedeclaredKeyAnnounce::DOMAIN.contains(RedeclaredKeyAnnounce::Again));
                assert_eq!(
                    SessionPolicy::of_original(pico).redeclared_key_announce(),
                    RedeclaredKeyAnnounce::Again
                );
            }
            if !ReplyErrKey::STATED && !ReplyErrKey::own_allowance_stated(pico) {
                assert!(ReplyErrKey::DOMAIN.contains(ReplyErrKey::Empty));
                assert_eq!(
                    SessionPolicy::of_original(pico).reply_err_key(),
                    ReplyErrKey::Empty
                );
            }
            if !ReplyErrQos::STATED && !ReplyErrQos::own_allowance_stated(pico) {
                assert!(ReplyErrQos::DOMAIN.contains(ReplyErrQos::DataBlock));
                assert_eq!(
                    SessionPolicy::of_original(pico).reply_err_qos(),
                    ReplyErrQos::DataBlock
                );
            }
            if !UnwritableReply::STATED && !UnwritableReply::own_allowance_stated(pico) {
                assert!(UnwritableReply::DOMAIN.contains(UnwritableReply::Refuse));
                assert_eq!(
                    SessionPolicy::of_original(pico).unwritable_reply(),
                    UnwritableReply::Refuse
                );
            }
            // No original states a value of its own: cell `Z_QUERY_TARGET_ALL 0 scene` and cell
            // `Z_QUERY_TARGET_ALL_COMPLETE 0 scene`.
            assert_eq!(
                SessionPolicy::of_original(pico).request_target(),
                RequestTarget::DEFAULT
            );
            if !ConsolidationNumbering::STATED
                && !ConsolidationNumbering::own_allowance_stated(pico)
            {
                assert!(ConsolidationNumbering::DOMAIN.contains(ConsolidationNumbering::NoneAtZero));
                assert_eq!(
                    SessionPolicy::of_original(pico).consolidation_numbering(),
                    ConsolidationNumbering::NoneAtZero
                );
            }
            if !LivelinessInterestQos::STATED && !LivelinessInterestQos::own_allowance_stated(pico)
            {
                assert!(LivelinessInterestQos::DOMAIN.contains(LivelinessInterestQos::Omit));
                assert_eq!(
                    SessionPolicy::of_original(pico).liveliness_interest_qos(),
                    LivelinessInterestQos::Omit
                );
            }
            if !RetractionNaming::STATED && !RetractionNaming::own_allowance_stated(pico) {
                assert!(RetractionNaming::DOMAIN.contains(RetractionNaming::Declared));
                assert_eq!(
                    SessionPolicy::of_original(pico).retraction_naming(),
                    RetractionNaming::Declared
                );
            }
            if !EntityKeyDeclaration::STATED && !EntityKeyDeclaration::own_allowance_stated(pico) {
                assert!(EntityKeyDeclaration::DOMAIN.contains(EntityKeyDeclaration::ZenohPico));
                assert_eq!(
                    SessionPolicy::of_original(pico).entity_key_declaration(),
                    EntityKeyDeclaration::ZenohPico
                );
            }
            if !LinkRefusal::STATED && !LinkRefusal::own_allowance_stated(pico) {
                assert!(LinkRefusal::DOMAIN.contains(LinkRefusal::Fin));
                assert_eq!(
                    SessionPolicy::of_original(pico).link_refusal(),
                    LinkRefusal::Fin
                );
            }
            if !FragmentFirstAfterGap::STATED && !FragmentFirstAfterGap::own_allowance_stated(pico)
            {
                assert!(FragmentFirstAfterGap::DOMAIN.contains(FragmentFirstAfterGap::Drop));
                assert_eq!(
                    SessionPolicy::of_original(pico).fragment_first_after_gap(),
                    FragmentFirstAfterGap::Drop
                );
            }
            if !TcpKeepalive::STATED && !TcpKeepalive::own_allowance_stated(pico) {
                assert!(TcpKeepalive::DOMAIN.contains(TcpKeepalive::On));
                assert_eq!(
                    SessionPolicy::of_original(pico).tcp_keepalive(),
                    TcpKeepalive::On
                );
            }
            if !LossClose::STATED && !LossClose::own_allowance_stated(pico) {
                assert!(LossClose::DOMAIN.contains(LossClose::ClientSessions));
                assert_eq!(
                    SessionPolicy::of_original(pico).loss_close(),
                    LossClose::ClientSessions
                );
            }
            if !ReplyExtChain::STATED && !ReplyExtChain::own_allowance_stated(pico) {
                assert!(ReplyExtChain::DOMAIN.contains(ReplyExtChain::Refuse));
                assert_eq!(
                    SessionPolicy::of_original(pico).reply_ext_chain(),
                    ReplyExtChain::Refuse
                );
            }
            if !StaleSnChain::STATED && !StaleSnChain::own_allowance_stated(pico) {
                assert!(StaleSnChain::DOMAIN.contains(StaleSnChain::End));
                assert_eq!(
                    SessionPolicy::of_original(pico).stale_sn_chain(),
                    StaleSnChain::End
                );
            }
            if !InitialPushRemote::STATED && !InitialPushRemote::own_allowance_stated(pico) {
                assert!(InitialPushRemote::DOMAIN.contains(InitialPushRemote::AnyRole));
                assert_eq!(
                    SessionPolicy::of_original(pico).initial_push_remote(),
                    InitialPushRemote::AnyRole
                );
            }
            if !Droppable::STATED && !Droppable::own_allowance_stated(pico) {
                assert!(Droppable::DOMAIN.contains(Droppable::CongestionControl));
                assert_eq!(
                    SessionPolicy::of_original(pico).droppable(),
                    Droppable::CongestionControl
                );
            }
            if !LinkLease::STATED && !LinkLease::own_allowance_stated(pico) {
                assert!(LinkLease::DOMAIN.contains(LinkLease::DiallerAdopts));
                assert_eq!(
                    SessionPolicy::of_original(pico).link_lease(),
                    LinkLease::DiallerAdopts
                );
            }
            if !OpenInitialSn::STATED && !OpenInitialSn::own_allowance_stated(pico) {
                assert!(OpenInitialSn::DOMAIN.contains(OpenInitialSn::Zero));
                assert_eq!(
                    SessionPolicy::of_original(pico).open_initial_sn(),
                    OpenInitialSn::Zero
                );
            }
            if !JoinSnResolution::STATED && !JoinSnResolution::own_allowance_stated(pico) {
                assert!(JoinSnResolution::DOMAIN.contains(JoinSnResolution::Own));
                assert_eq!(
                    SessionPolicy::of_original(pico).join_sn_resolution(),
                    JoinSnResolution::Own
                );
            }
            if !LeaseExpiry::STATED && !LeaseExpiry::own_allowance_stated(pico) {
                assert!(LeaseExpiry::DOMAIN.contains(LeaseExpiry::OnceALease));
                assert_eq!(
                    SessionPolicy::of_original(pico).lease_expiry(),
                    LeaseExpiry::OnceALease
                );
            }
            if !EstablishmentFailure::STATED && !EstablishmentFailure::own_allowance_stated(pico) {
                assert!(EstablishmentFailure::DOMAIN.contains(EstablishmentFailure::Fin));
                assert_eq!(
                    SessionPolicy::of_original(pico).establishment_failure(),
                    EstablishmentFailure::Fin
                );
            }
            if !MulticastLinkRequiresIface::STATED
                && !MulticastLinkRequiresIface::own_allowance_stated(pico)
            {
                assert!(MulticastLinkRequiresIface::DOMAIN.contains(MulticastLinkRequiresIface::On));
                assert!(SessionPolicy::of_original(pico).multicast_link_requires_iface());
            }
        }
        for (original, serves) in [
            (Original::ZenohC, cfg!(feature = "original-zenoh-c")),
            (Original::Zenoh, cfg!(feature = "original-zenoh")),
        ] {
            // zenoh reads each link on a task of its own, so its presets read a session's faces
            // from several threads at once.
            if serves
                && cfg!(feature = "carries-concurrent-reads")
                && !ConcurrentReads::STATED
                && !ConcurrentReads::own_allowance_stated(original)
            {
                assert!(
                    ConcurrentReads::DOMAIN.contains(ConcurrentReads::On),
                    "{}",
                    original.id()
                );
                assert!(
                    SessionPolicy::of_original(original).concurrent_reads(),
                    "{}",
                    original.id()
                );
            }
            if serves
                && cfg!(feature = "carries-local-subscriber")
                && !LocalSubscriber::STATED
                && !LocalSubscriber::own_allowance_stated(original)
            {
                assert!(
                    LocalSubscriber::DOMAIN.contains(LocalSubscriber::On),
                    "{}",
                    original.id()
                );
                assert!(
                    SessionPolicy::of_original(original).local_subscriber(),
                    "{}",
                    original.id()
                );
            }
        }
    }

    /// A build that serves zenoh's ABI or zenoh-c's alone, and states neither a policy only the
    /// build decides that the original gives a value of its own nor that value's allowance, is
    /// built at that value, and a session the build opens at its defaults runs it, as one of that
    /// ABI does. A build of no original, of zenoh-pico's, or of two, opens at the default,
    /// zenoh-pico's own. Turned red by a default that reads zenoh-pico's value in a build that
    /// serves zenoh or zenoh-c alone (`unstated`), or the original's in another.
    #[test]
    fn a_build_that_serves_zenoh_or_zenoh_c_alone_opens_at_its_values_of_the_build_only_policies() {
        let zenoh = cfg!(feature = "original-zenoh");
        let zenoh_c = cfg!(feature = "original-zenoh-c");
        let served = match (cfg!(feature = "original-zenoh-pico"), zenoh_c, zenoh) {
            (false, true, false) => Some(Original::ZenohC),
            (false, false, true) => Some(Original::Zenoh),
            _ => None,
        };
        let defaults = SessionPolicy::defaults();
        let unstated = |stated: bool, allowance: fn(Original) -> bool| {
            !stated && served.is_none_or(|original| !allowance(original))
        };
        if unstated(LeaseExpiry::STATED, LeaseExpiry::own_allowance_stated) {
            let opens = if served.is_some() {
                LeaseExpiry::AfterLastReceipt
            } else {
                LeaseExpiry::OnceALease
            };
            assert_eq!(
                <LeaseExpiry as PolicyValue>::DEFAULT,
                opens,
                "the build default, served alone: {served:?}"
            );
            assert_eq!(defaults.lease_expiry(), opens);
        }
        if unstated(
            HeldRepliesAtDeadline::STATED,
            HeldRepliesAtDeadline::own_allowance_stated,
        ) {
            let opens = if served.is_some() {
                HeldRepliesAtDeadline::Deliver
            } else {
                HeldRepliesAtDeadline::Discard
            };
            assert_eq!(defaults.held_replies_at_deadline(), opens);
        }
        if unstated(
            ConsolidationTie::STATED,
            ConsolidationTie::own_allowance_stated,
        ) {
            let opens = if served.is_some() {
                ConsolidationTie::Last
            } else {
                ConsolidationTie::First
            };
            assert_eq!(defaults.consolidation_tie(), opens);
        }
    }

    /// Under `once-a-lease` the lease is judged a lease apart from the open, and a peer is lost at
    /// the judgment after the first at or after its last receipt: a receipt in the same lease moves
    /// nothing, one in a judgment's own millisecond counts for that judgment, and a peer that never
    /// spoke after the open is lost a lease after it. The peer is lost at least a lease and less
    /// than two after it was heard. A lease of zero is judged each millisecond, and one past the
    /// clock loses no peer and overflows nothing. The CONTROL is zenoh's rule over the same
    /// receipts, lost a lease after each. A rule the build's domain leaves out is read as the
    /// build's. Turned red by judgments off a lease apart or not counted
    /// from the open, by one that keeps a peer heard at or before the last, or by a sum that wraps.
    #[test]
    fn once_a_lease_loses_a_peer_at_the_second_judgment_after_it_was_heard() {
        use crate::policy_binding::PolicyValue;
        const PICO: LeaseExpiry = LeaseExpiry::OnceALease;
        const ZENOH: LeaseExpiry = LeaseExpiry::AfterLastReceipt;
        for rule in [PICO, ZENOH] {
            if !LeaseExpiry::DOMAIN.contains(rule) {
                assert_eq!(
                    rule.lost_at(1_000, 1_041, 40),
                    LeaseExpiry::DEFAULT.lost_at(1_000, 1_041, 40),
                    "{rule:?}: read as the build's"
                );
            }
        }
        if LeaseExpiry::DOMAIN.contains(ZENOH) {
            assert_eq!(ZENOH.lost_at(0, 10, 100), 111, "CONTROL");
            assert_eq!(ZENOH.lost_at(1_000, 1_000, 10_000), 11_001, "CONTROL");
            assert_eq!(ZENOH.lost_at(7, 7, 0), 8, "CONTROL");
        }
        if LeaseExpiry::DOMAIN.contains(PICO) {
            assert_eq!(PICO.lost_at(0, 10, 100), 200);
            assert_eq!(
                PICO.lost_at(0, 99, 100),
                200,
                "the same lease moves nothing"
            );
            assert_eq!(
                PICO.lost_at(0, 100, 100),
                200,
                "one at the judgment counts for that judgment"
            );
            assert_eq!(PICO.lost_at(0, 101, 100), 300, "and one after it does not");
            assert_eq!(PICO.lost_at(0, 100, 40), 160, "the lease judged by");
            assert_eq!(
                PICO.lost_at(1_000, 9_000, 10_000),
                21_000,
                "the judgments count from the open"
            );
            assert_eq!(
                PICO.lost_at(1_000, 1_000, 10_000),
                11_000,
                "a peer that never spoke after the open is lost a lease after it"
            );
            for heard_ms in [1_000, 1_001, 1_039, 1_040, 1_041, 1_099, 5_000] {
                let lost = PICO.lost_at(1_000, heard_ms, 40);
                assert_eq!((lost - 1_000) % 40, 0, "{lost}: a judgment");
                assert!(
                    lost >= heard_ms + 40 && lost < heard_ms + 2 * 40,
                    "{lost}: at least a lease and less than two after {heard_ms}"
                );
            }
            assert_eq!(
                PICO.lost_at(u64::MAX, 250, 100),
                399,
                "judged at 99, 199, 299 and 399 from the instant before the clock's first"
            );
            assert_eq!(
                PICO.lost_at(7, 7, 0),
                8,
                "no lease is judged each millisecond"
            );
        }
        for rule in [PICO, ZENOH] {
            assert_eq!(rule.lost_at(7, 9, u64::MAX), u64::MAX, "{rule:?}");
        }
    }

    /// The rule the build opens with loses a peer when the tests of the machines that read it say it
    /// does ([`LeaseExpiry::lapse_ms`]), which counts the judgments one by one. Turned red by a
    /// rule whose arithmetic leaves them.
    #[test]
    fn the_builds_rule_loses_a_peer_at_the_judgment_the_tests_count_to() {
        let rule = <LeaseExpiry as PolicyValue>::DEFAULT;
        assert_eq!(
            rule,
            LeaseExpiry::of_the_build(LeaseExpiry::AfterLastReceipt, LeaseExpiry::OnceALease)
        );
        for heard_ms in 100..450 {
            assert_eq!(
                rule.lost_at(100, heard_ms, 100),
                LeaseExpiry::lapse_ms(100, heard_ms, 100),
                "heard at {heard_ms}"
            );
        }
    }

    /// `ask` opens whatever the links' forms, and `omit` only where every link is `shared`.
    /// Turned red by an `admitted` that lets `omit` through without the shared form.
    #[test]
    fn omitting_the_key_expressions_is_admitted_only_where_every_link_is_shared() {
        for every_link_shared in [false, true] {
            assert!(LivelinessInterestKeyexprs::Ask.admitted(every_link_shared));
        }
        assert!(LivelinessInterestKeyexprs::Omit.admitted(true));
        assert!(!LivelinessInterestKeyexprs::Omit.admitted(false));
    }

    /// Every policy defaults to zenoh-pico's own value, the core's default; zenoh and zenoh-c
    /// state theirs in `original_default` and their ABIs open at it. A build whose environment
    /// states a policy holds that instead, and one built for zenoh's or zenoh-c's ABI alone builds
    /// a policy only the build decides at that original's value. The TLS refusal is `on` only
    /// where the build carries its code, and folds to `off` where it does not. Turned red by a
    /// default left at zenoh's value in deploy/wz-config.toml.
    #[test]
    fn every_policy_defaults_to_zenoh_picos_own_value() {
        macro_rules! pico {
            ($policy:ident, $value:expr) => {
                assert!(
                    $policy::STATED || $policy::DEFAULT == $value,
                    "{}: the build default is zenoh-pico's own value",
                    <$policy as PolicyValue>::POLICY
                );
            };
        }
        pico!(TxExpiryKeepsSession, TxExpiryKeepsSession::On);
        pico!(MulticastLinkRequiresIface, MulticastLinkRequiresIface::On);
        pico!(CrossingLinks, CrossingLinks::KeepEach);
        pico!(HandshakeCookie, HandshakeCookie::Unchecked);
        pico!(HeldPublishDrop, HeldPublishDrop::EveryFace);
        pico!(AggregateFilterMatch, AggregateFilterMatch::Equals);
        pico!(LookupAfterLoss, LookupAfterLoss::On);
        pico!(ScoutMulticastInterfaces, ScoutMulticastInterfaces::Off);
        pico!(ClientConnectHoldsEndpoint, ClientConnectHoldsEndpoint::Off);
        pico!(DeclareQosExt, DeclareQosExt::Implied);
        pico!(RedeclaredKeyAnnounce, RedeclaredKeyAnnounce::Again);
        pico!(InitialPushInterestId, InitialPushInterestId::Zero);
        pico!(ReplyErrKey, ReplyErrKey::Empty);
        pico!(ReplyErrQos, ReplyErrQos::DataBlock);
        pico!(UnwritableReply, UnwritableReply::Refuse);
        pico!(ConsolidationNumbering, ConsolidationNumbering::NoneAtZero);
        pico!(LivelinessInterestQos, LivelinessInterestQos::Omit);
        pico!(JoinSnResolution, JoinSnResolution::Own);
        pico!(OpenInitialSn, OpenInitialSn::Zero);
        pico!(LinkLease, LinkLease::DiallerAdopts);
        pico!(Droppable, Droppable::CongestionControl);
        pico!(InitialPushRemote, InitialPushRemote::AnyRole);
        pico!(FragmentFirstAfterGap, FragmentFirstAfterGap::Drop);
        pico!(StaleSnChain, StaleSnChain::End);
        pico!(ReplyExtChain, ReplyExtChain::Refuse);
        pico!(TcpKeepalive, TcpKeepalive::On);
        pico!(LossClose, LossClose::ClientSessions);
        pico!(Reconnect, Reconnect::AsMode);
        pico!(LinkRefusal, LinkRefusal::Fin);
        pico!(EstablishmentFailure, EstablishmentFailure::Fin);
        let tls = if cfg!(feature = "carries-tls-empty-roots-refused") {
            TlsEmptyRootsRefused::On
        } else {
            TlsEmptyRootsRefused::Off
        };
        pico!(TlsEmptyRootsRefused, tls);
        assert!(
            TxExpiryKeepsSession::STATED || SessionPolicy::defaults().tx_expiry_keeps_session(),
            "a session the build opens keeps itself past a blocking message's deadline"
        );
        if cfg!(feature = "original-zenoh") || cfg!(feature = "original-zenoh-c") {
            return;
        }
        pico!(HeldRepliesAtDeadline, HeldRepliesAtDeadline::Discard);
        pico!(ConsolidationTie, ConsolidationTie::First);
        pico!(RetractionNaming, RetractionNaming::Declared);
        pico!(EntityKeyDeclaration, EntityKeyDeclaration::ZenohPico);
        pico!(LeaseExpiry, LeaseExpiry::OnceALease);
        pico!(EndpointPairRule, EndpointPairRule::Pico);
    }
}

#[cfg(test)]
mod send_without_link_tests {
    use super::SendWithoutLink;
    use crate::WhatAmI;

    /// A client under `refuse` answers a write its link failed, as zenoh-pico's client does; a
    /// peer and a router do not under either value, and no session does under `accept`. Turned
    /// red by a rule that reads the role alone or the policy alone.
    #[test]
    fn a_client_under_refuse_alone_answers_a_failed_write() {
        assert!(SendWithoutLink::Refuse.fails_unsent(WhatAmI::Client));
        assert!(!SendWithoutLink::Accept.fails_unsent(WhatAmI::Client));
        for role in [WhatAmI::Peer, WhatAmI::Router] {
            assert!(!SendWithoutLink::Refuse.fails_unsent(role), "{role:?}");
            assert!(!SendWithoutLink::Accept.fails_unsent(role), "{role:?}");
        }
    }

    /// A write made while the session holds no transport is refused under `refuse` alone.
    /// Turned red by a rule that answers it by the session's role, or refuses it under `accept`.
    #[test]
    fn a_write_with_no_transport_is_refused_under_refuse_alone() {
        assert!(SendWithoutLink::Refuse.refuses_unlinked());
        assert!(!SendWithoutLink::Accept.refuses_unlinked());
    }
}
