// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tag of a datagram link over `udp/` (`wz_session_core::link_tag`): a Close the network kept back
//! ends no later session of the same two addresses once both ends said the tag, and is heard as it
//! always was where one of them does not know it.

use core::num::NonZeroU32;

use wz_session_core::link_tag::{said, LINK_TAG_EXT_HEADER};
use wz_session_core::policy::{DatagramCloseTag, LinkRefusal};

use super::*;
use crate::tests::sim::KeptDatagram;

/// The Z flag of a transport message, which announces a chain of extensions.
const CHAINED: u8 = 0x80;

/// `policy` with the tag on.
fn tagging(mut policy: SessionPolicy) -> SessionPolicy {
    policy
        .select_datagram_close_tag(DatagramCloseTag::On)
        .expect("the build carries the tag");
    policy
}

/// `message`, which has no chain, saying `tag`, one byte on the wire.
fn saying(tag: u8, message: &[u8]) -> Vec<u8> {
    let mut message = message.to_vec();
    message[0] |= CHAINED;
    message.extend([LINK_TAG_EXT_HEADER, tag]);
    message
}

/// The tag `tag`.
fn tag(tag: u8) -> Option<NonZeroU32> {
    NonZeroU32::new(u32::from(tag))
}

/// The Close of a session whose link says `tag`.
fn close_of(tag: Option<NonZeroU32>) -> Vec<u8> {
    let mut wire = [0u8; 16];
    let len = wz_session_core::tx_buf::over_slice(&mut wire, |out| {
        wz_session_core::handshake_encode::write_close_of_link(out, 0, true, tag);
        Ok(())
    })
    .expect("a Close fits");
    wire[..len].to_vec()
}

impl Node {
    /// Begin a try whose InitSyn says `with`: the cookie of the InitAck, which says it back.
    fn begins_saying(&mut self, sim: &Sim, with: u8) -> Result<Vec<u8>, String> {
        let heard = self.says(sim, &saying(with, &Self::init_syn(Self::ZID)));
        let cookie = Self::cookie(&heard)?;
        if said(&heard[0]) != tag(with) {
            return Err(format!("the InitAck says another tag: {heard:02x?}"));
        }
        Ok(cookie)
    }

    /// End the handshake of `cookie` by an OpenSyn that says `with`, answered by an OpenAck that does.
    fn ends_saying(&mut self, sim: &Sim, with: u8, cookie: &[u8]) -> Result<(), String> {
        let heard = self.says(sim, &saying(with, &Self::open_syn(cookie)));
        let first = heard.first().map_or(&[][..], Vec::as_slice);
        if Message::of_header(first.first().copied()) != Message::OpenAck
            || said(first) != tag(with)
        {
            return Err(format!("no OpenAck of the tag: {heard:02x?}"));
        }
        Ok(())
    }
}

/// The cookies by which an OpenSyn opens the one link they were made for. A build that mints none holds
/// every accept, and reads `stateless` as the configured one.
const OF_ITS_LINK: &[HandshakeCookie] = if cfg!(feature = "accept-cookie") {
    &[HandshakeCookie::Drawn, HandshakeCookie::Stateless]
} else {
    &[HandshakeCookie::Drawn]
};

/// The cookies that are no link's own.
const OF_NO_LINK: &[HandshakeCookie] = &[HandshakeCookie::Fixed, HandshakeCookie::Unchecked];

/// Run `cell` under every value of what an acceptor makes of a message out of its step ([`policies`]),
/// each cookie of `cookies` and every seed, and tell of each that failed.
fn each_policy(
    cookies: &[HandshakeCookie],
    cell: impl Fn(u64, SessionPolicy) -> Result<(), String>,
) {
    let mut each: Vec<SessionPolicy> = Vec::new();
    for mut policy in policies() {
        for cookie in cookies {
            if policy.select_handshake_cookie(*cookie).is_ok()
                && !each.iter().any(|had| named(had) == named(&policy))
            {
                each.push(policy);
            }
        }
    }
    assert!(
        !each.is_empty(),
        "CONTROL: the build has none of {cookies:?}"
    );
    let red = Mutex::new(Vec::new());
    for policy in each {
        each_seed(|seed| {
            if let Err(why) = cell(seed, policy) {
                let cell = format!("seed {seed:#x}, {}", named(&policy));
                red.lock().unwrap().push(format!("{cell}: {why}"));
            }
        });
    }
    let red = red.into_inner().unwrap();
    assert!(red.is_empty(), "{}", red.join("\n"));
}

/// A listener passes over the Close of the session before, whichever step the next one from that address
/// is in, and one that says no tag once that one is open; and ends with that one's own. Turned red by a
/// port that hands a Close to the link that stands (`PortRows::route_close`), and, for the one that
/// says none, by a session that reads each Close as its own (`SessionLinkActions::hears`).
#[test]
fn a_late_close_ends_no_later_session_of_the_address() {
    each_policy(OF_ITS_LINK, |seed, policy| {
        let sim = Sim::new(seed);
        let listener = udp_listening(&sim, 1, 4, tagging(policy));
        let _steps = sim.beside(&listener);
        let mut node = Node::on(DIALLER);
        let cookie = node.begins_saying(&sim, 1)?;
        node.ends_saying(&sim, 1, &cookie)?;
        let late = saying(1, &Node::CLOSE);
        node.says(&sim, &late);
        if listener.faces_up() != 0 {
            return Err("CONTROL: its own Close ends the first".to_owned());
        }

        let cookie = node.begins_saying(&sim, 2)?;
        let heard = node.says(&sim, &late);
        if !heard.is_empty() {
            return Err(format!("the half-open link answers it by {heard:02x?}"));
        }
        node.ends_saying(&sim, 2, &cookie)?;
        for close in [&late[..], &Node::CLOSE] {
            let heard = node.says(&sim, close);
            if !heard.is_empty() || listener.faces_up() != 1 {
                return Err(format!("{close:02x?} ends the next, {heard:02x?} heard"));
            }
        }
        node.says(&sim, &saying(2, &Node::CLOSE));
        match listener.faces_up() {
            0 => Ok(()),
            up => Err(format!("{up} links behind the Close of its own tag")),
        }
    });
}

/// A dialled session passes over a Close from its peer's address that says another tag, or none, and
/// ends with the one that says its own. Turned red by a session that reads each Close as its own
/// (`SessionLinkActions::hears`).
#[test]
fn a_dialled_session_ends_by_the_close_of_its_own_tag_alone() {
    each_policy(OF_ITS_LINK, |seed, policy| {
        let policy = tagging(policy);
        let sim = Sim::new(seed);
        let listener = udp_listening(&sim, 1, 4, policy);
        let _steps = sim.beside(&listener);
        let dialled = dialled(&sim, policy)?;
        let own = said(&dialled.sent()[0].1).ok_or("the InitSyn says no tag")?;
        let other = NonZeroU32::new(own.get() ^ 1).unwrap_or(NonZeroU32::MAX);
        for close in [close_of(Some(other)), close_of(None)] {
            if dialled.ends_by(&sim, &close) {
                return Err(format!("{close:02x?} ends it"));
            }
        }
        let close = close_of(Some(own));
        if !dialled.ends_by(&sim, &close) {
            return Err(format!("its own {close:02x?} ends it not"));
        }
        Ok(())
    });
}

/// Each datagram of a world, and who sent it.
type Sent = Vec<(SocketAddr, Vec<u8>)>;

/// A session [`dialled`] opened to [`PORT`], and every datagram of the world since.
struct DialledSession {
    engine: EngineHold<IpEngine>,
    sent: Arc<Mutex<Sent>>,
    _steps: super::super::sim::Beside,
}

/// Open a session to the listener of `sim` under `policy`, and step it beside the world.
fn dialled(sim: &Sim, policy: SessionPolicy) -> Result<DialledSession, String> {
    let sent: Arc<Mutex<Sent>> = Arc::default();
    let into = Arc::clone(&sent);
    sim.carry_by(move |from, bytes| {
        into.lock().unwrap().push((from, bytes.to_vec()));
        Carried::Once
    });
    sim.spend_idle_waits();
    sim.waits_block();
    let engine = udp_dialling(sim, policy, OPEN_MS).map_err(|refused| format!("{refused:?}"))?;
    let steps = sim.beside(&engine);
    sim.turns_to_rest();
    Ok(DialledSession {
        engine,
        sent,
        _steps: steps,
    })
}

impl DialledSession {
    /// What was sent so far, the session's InitSyn first.
    fn sent(&self) -> Sent {
        self.sent.lock().unwrap().clone()
    }

    /// Whether `close`, come from the listener's address to the session's first link, ends it: a session
    /// that lost its link dials again.
    fn ends_by(&self, sim: &Sim, close: &[u8]) -> bool {
        sim.arrive_again(&KeptDatagram {
            from: PORT,
            to: self.sent()[0].0,
            bytes: close.to_vec(),
        });
        sim.turns_to_rest();
        let dials = self
            .sent()
            .iter()
            .filter(|(from, bytes)| udp_message(*from, bytes) == Message::InitSyn)
            .count();
        self.engine.faces_up() == 0 || dials > 1
    }
}

/// Two ends that know the tag say the one of the InitSyn on the whole handshake, where the listener
/// opens a link by that link's cookie alone. Where either does not know it, or it opens by another,
/// nothing but the InitSyn of a dialler that does says one, and the Close that says none ends the
/// session at each end. Turned red by an end that says a tag its peer did not say back, and by one that
/// passes over a Close of a peer it never heard say one.
#[test]
fn an_end_that_knows_no_tag_is_heard_as_before() {
    for (dials, listens, cookies) in [
        (true, true, OF_ITS_LINK),
        (true, true, OF_NO_LINK),
        (true, false, OF_ITS_LINK),
        (false, true, OF_ITS_LINK),
        (false, true, OF_NO_LINK),
        (false, false, OF_ITS_LINK),
    ] {
        let both = dials && listens && cookies == OF_ITS_LINK;
        each_policy(cookies, |seed, policy| {
            let of = |tags| if tags { tagging(policy) } else { policy };
            let cell = |why: String| format!("dialler {dials}, listener {listens}: {why}");
            let sim = Sim::new(seed);
            let listener = udp_listening(&sim, 1, 4, of(listens));
            let _steps = sim.beside(&listener);
            let dialled = dialled(&sim, of(dials)).map_err(cell)?;
            let sent = dialled.sent();
            let own = said(&sent[0].1);
            if own.is_some() != dials {
                return Err(cell(format!("the InitSyn says {own:?}")));
            }
            for (from, bytes) in &sent[1..] {
                let message = udp_message(*from, bytes);
                let expected = own.filter(|_| both && HANDSHAKE.contains(&message));
                if said(bytes) != expected {
                    return Err(cell(format!("{message:?} says {:?}", said(bytes))));
                }
            }
            if !both && !dialled.ends_by(&sim, &close_of(None)) {
                return Err(cell("a Close that says none ends it not".to_owned()));
            }
            Ok(())
        });
        if dials {
            continue;
        }
        each_policy(cookies, |seed, policy| {
            let sim = Sim::new(seed);
            let policy = if listens { tagging(policy) } else { policy };
            let listener = udp_listening(&sim, 1, 4, policy);
            let _steps = sim.beside(&listener);
            let mut node = Node::on(DIALLER);
            node.opens(&sim, Node::ZID)?;
            node.says(&sim, &Node::CLOSE);
            match listener.faces_up() {
                0 => Ok(()),
                up => Err(format!("listener {listens}: {up} links behind the Close")),
            }
        });
    }
}

/// A listener that opens a link for an OpenSyn that echoes no cookie of that link, configured or not
/// read, says no tag to a dialler that said one: the OpenSyn of a try that knew none may then open the
/// link of the next one, which knows it, and each end of that link hears the Close the other says.
/// Turned red by a listener that answers a tag whatever its cookie
/// (`SessionLinkActions::opens_by_its_own_cookie`).
#[test]
fn a_link_another_tries_open_syn_opened_hears_its_peers_close() {
    each_policy(OF_NO_LINK, |seed, policy| {
        let sim = Sim::new(seed);
        let listener = udp_listening(&sim, 1, 4, tagging(policy));
        let _steps = sim.beside(&listener);
        let mut node = Node::on(DIALLER);
        let untagged = Node::cookie(&node.says(&sim, &Node::init_syn(Node::ZID)))?;

        let heard = node.says(&sim, &saying(2, &Node::init_syn(Node::ZID)));
        Node::cookie(&heard)?;
        // What the dialler of this try says from here on, and takes of its peer.
        let of_try = said(&heard[0]);
        let heard = node.says(&sim, &Node::open_syn(&untagged));
        let answer = heard.first().map_or(&[][..], Vec::as_slice);
        if Message::of_header(answer.first().copied()) != Message::OpenAck
            || listener.faces_up() != 1
        {
            return Err(format!(
                "CONTROL: the late OpenSyn opens the link: {heard:02x?}"
            ));
        }
        if said(answer) != of_try {
            return Err(format!(
                "the dialler of {of_try:?} is deaf to {answer:02x?}"
            ));
        }
        node.says(&sim, &close_of(of_try));
        match listener.faces_up() {
            0 => Ok(()),
            up => Err(format!("{up} links behind the Close of {of_try:?}")),
        }
    });
}

/// An open between two ends that say the tag is made as any is, whatever its network does to one message
/// of the handshake, each dial from a port of its own or all from one address: a try that begins anew
/// has a tag of its own, and what the network brings of the last one is not the new one's. So is one to
/// a listener whose cookie is no link's own, which answers none.
#[test]
fn an_open_that_says_the_tag_is_made_past_a_lost_or_repeated_message() {
    let cookies = [OF_ITS_LINK, OF_NO_LINK].concat();
    for (relayed, fault) in relays().flat_map(|relayed| faults().map(move |f| (relayed, f))) {
        each_policy(&cookies, |seed, policy| {
            let policy = tagging(policy);
            let sim = Sim::new(seed);
            let listener = udp_listening(&sim, 1, 4, policy);
            set(&sim, fault, udp_message);
            if relayed {
                sim.relay(DIALLER, RELAY);
            }
            opens(&sim, &listener, fault.most_ms(), || {
                udp_dialling(&sim, policy, OPEN_MS)
            })
            .map_err(|why| format!("relayed {relayed}, {fault:?}: {why}"))
        });
    }
}

/// A listener with no place for the link, which tells its peer so by a Close, says on it the tag of the
/// InitSyn it refuses, and none under a policy that is off. Turned red by a refusal that writes the
/// Close without it (`refuse_with_reason`).
#[test]
fn a_refused_link_is_told_so_by_a_close_of_its_tag() {
    for on in [true, false] {
        each_policy(OF_ITS_LINK, |seed, policy| {
            let mut policy = if on { tagging(policy) } else { policy };
            policy
                .select_link_refusal(LinkRefusal::CloseWithReason)
                .map_err(|_| "the build tells no reason")?;
            let sim = Sim::new(seed);
            let listener = udp_listening(&sim, 1, 1, policy);
            let _steps = sim.beside(&listener);
            let mut first = Node::on(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4)));
            first.opens(&sim, Node::ZID + 1)?;
            let mut node = Node::on(DIALLER);
            let heard = node.says(&sim, &saying(5, &Node::init_syn(Node::ZID)));
            let refused = if on {
                saying(5, &[0x03, MAX_LINKS])
            } else {
                vec![0x03, MAX_LINKS]
            };
            if heard != [refused] {
                return Err(format!("on {on}: told {heard:02x?}"));
            }
            Ok(())
        });
    }
}
