// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The delivery of a sample to the session's subscribers one at a time, in a session whose read
//! steps its one link itself (`direct`): a Push read where its frame lies, and a put of the
//! session's own.
//!
//! The record is read into its sample under the session's lock, and every subscriber its key
//! reaches is pinned there: a call begun on each one's row, the rows as that one hold of the lock
//! finds them, as zenoh-pico's delivery takes the subscriptions a key reaches under its lock
//! (`vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_get_infos`). The lock is
//! let go of, and the sample is handed to each callback in the table's order, each call ended with
//! no lock held, so a callback finds the session free; a row undeclared meanwhile keeps its slot
//! until its last call ended, and is then let go of under the lock and dropped after it. A
//! subscriber a callback declares is handed the next sample, not this one. The calls and the key
//! lie in this frame; the tables keep nothing of a delivery under way.
//!
//! The key is the frame's own literal, or written whole into a buffer of this frame: nothing the
//! sample borrows lies in the face's peer, whose row any hold of the session may reach
//! exclusively while the calls run (an answer to a peer's Interest from another thread, or from a
//! callback that declares). The frame is the pump's, which a close leaves to the read that steps
//! it.

use super::*;
use wz_capi_port::EngineCallbacks;

#[cfg(feature = "liveliness")]
use super::registry::KnownTokens;
use wz_session_core::bounded::PinRoom;
#[cfg(feature = "liveliness")]
use wz_session_core::declare::liveliness_subscriber::TokenNews;
#[cfg(feature = "liveliness")]
use wz_session_core::link_restriction::KeyHolders;
#[cfg(all(
    feature = "liveliness",
    any(wz_counts_others, feature = "liveliness-by-key")
))]
use wz_session_core::peer_tables::TokenRow;
#[cfg(feature = "queryable")]
use wz_session_core::query::pinned::PinnedQuery;
#[cfg(feature = "liveliness")]
use wz_session_core::session_tables::PinnedFanOut;
use wz_session_core::session_tables::{PinReach, PinnedSubscribers};
#[cfg(feature = "liveliness-to-self")]
use wz_session_core::wire_id::EntityId;
#[cfg(feature = "liveliness-by-key")]
use {super::registry::TokenAt, wz_session_core::link_restriction::RowLinks};

/// How far the members of a group are told of that owe a get its Final (`Session::member_left`): the row
/// to read on from, and how many were named.
#[cfg(all(feature = "advanced", feature = "query", feature = "group"))]
#[derive(Default)]
struct MembersLeft {
    row: usize,
    named: u16,
}

/// The node of a leg, in a build that asks a get of one node by name.
#[cfg(all(feature = "advanced", feature = "query"))]
fn named(peer: Option<SessionZid>) -> Option<SessionZid> {
    peer.filter(|_| cfg!(feature = "get-to-peer"))
}

/// The keys a history owes its subscriber, each once, with the id of the first token on it.
#[cfg(feature = "liveliness-by-key")]
pub(super) type KnownKeys = alloc::vec::IntoIter<(u64, String)>;

/// A token of the session's own a hold declared or retracted, as its own liveliness subscribers are
/// told it once the hold is let go of (`Session::hand_own_token`).
#[cfg(feature = "liveliness-to-self")]
pub(super) struct OwnToken {
    pub(super) id: u64,
    /// What holds its key beside it ([`HeldKeys::key_holders`]).
    #[cfg(feature = "liveliness-by-key")]
    pub(super) holders: KeyHolders,
}

/// The session's own token an undeclaration takes out, read under the hold that does, and its key,
/// for the call that tells it gone past that hold (`Session::undeclare_heard_token`).
#[cfg(feature = "liveliness-to-self")]
#[derive(Default)]
pub(super) struct OwnGone {
    /// `None` where the hold found no token, or one the router's count tells of.
    pub(super) token: Option<OwnToken>,
    pub(super) key:
        wz_session_core::bounded::PlacedText<{ wz_session_core::caps::MAX_KEYEXPR_BYTES }>,
}

#[cfg(feature = "liveliness-to-self")]
impl OwnGone {
    /// Read the token `row` names, still in `core`'s tables.
    pub(super) fn read<
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    >(
        &mut self,
        core: &EngineState<L, C, Abi>,
        row: DeclaredRow,
    ) {
        let token = row
            .handle()
            .and_then(|handle| tables(&core.app).tokens().get(handle));
        // A key past the buffer's bound is no token's: none is held.
        if let Some(token) = token.filter(|token| self.key.push_str(token.key().as_str()).is_ok()) {
            let id = u64::from(token.id());
            self.token = Some(OwnToken {
                id,
                #[cfg(feature = "liveliness-by-key")]
                holders: core.key_holders(self.key.as_str(), Some(TokenAt::Own(id)), false),
            });
        }
    }
}

// How a session told of keys (`LivelinessToSelf::EachKey`) judges a token's news: from the
// tokens its faces' peers and the session itself hold, under the hold that changed them, and in no
// other place. zenoh's tables tell its session so (`zenoh/src/net/routing/dispatcher/token.rs` @
// `hat.remote_tokens_of(ctx.tables, &res)`): a token is told gone once no hat holds one on its key.
#[cfg(feature = "liveliness-by-key")]
pub(super) trait HeldKeys {
    /// What holds the key of `news`, of a token of the face at place `at`, beside that token.
    fn news_holders(&self, news: &TokenNews, at: usize) -> KeyHolders;

    /// What holds a token on `key` beside `but`: none in a session told of each token, and on a key
    /// no liveliness subscriber hears, which nothing asks. The tokens a lost link still owes the
    /// retraction of are held until each is told. `alone` says that no row beside `but` says the key
    /// (`TokenNews::said_alone`), and none is read for it.
    fn key_holders(&self, key: &str, but: Option<TokenAt>, alone: bool) -> KeyHolders;

    /// The keys alive now that the liveliness subscriber `id` hears, in the order its history reads
    /// them: what its history owes it, read under the hold that declares it, as zenoh's session
    /// reads them (`zenoh/src/api/session.rs` @ `let known_tokens = if history {`), so a key that
    /// comes alive after it is told once, as news. `None` in a session told of each token.
    fn known_keys(&self, id: u64) -> Option<KnownKeys>;
}

#[cfg(feature = "liveliness-by-key")]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> HeldKeys
    for EngineState<L, C, Abi>
{
    fn news_holders(&self, news: &TokenNews, at: usize) -> KeyHolders {
        let sample = news.sample();
        let but = TokenAt::Face(at, sample.token_id);
        self.key_holders(sample.keyexpr, Some(but), news.said_alone())
    }

    fn key_holders(&self, key: &str, but: Option<TokenAt>, alone: bool) -> KeyHolders {
        let mut holders = KeyHolders::default();
        let tables = tables(&self.app);
        let heard = || {
            tables.liveliness_subscribers().iter().any(|(_, row)| {
                wz_session_core::keyexpr_match::keyexpr_intersects(row.key().as_str(), key)
            })
        };
        if self.engine.config.liveliness_to_self != Some(LivelinessToSelf::EachKey)
            || alone
            || !heard()
        {
            return holders;
        }
        // SAFETY: the session's state is borrowed for the whole of this, and no row is written meanwhile.
        for token in unsafe { registry::tokens_on(&LentKeys::from(self.keys), key) } {
            match token {
                TokenRow::Peer { gone: true, .. } => {}
                TokenRow::Peer { face, id, .. } => {
                    if but == Some(TokenAt::Face(face, id)) {
                        continue;
                    }
                    // Those of a face that went and owes no retraction say nothing.
                    let place = self.faces.get(face);
                    if let Some(place) =
                        place.filter(|place| !place.told.departed() || place.row.retracting)
                    {
                        holders.hold(link_sets::face_link(&place.row));
                    }
                }
                TokenRow::Own(mut place) => {
                    let own = tables.tokens().next_from(&mut place);
                    if own.is_some_and(|own| but != Some(TokenAt::Own(u64::from(own.id())))) {
                        holders.hold_own();
                    }
                }
            }
        }
        holders
    }

    fn known_keys(&self, id: u64) -> Option<KnownKeys> {
        if self.engine.config.liveliness_to_self != Some(LivelinessToSelf::EachKey) {
            return None;
        }
        let subscribers = tables(&self.app).liveliness_subscribers();
        let (_, row) = subscribers
            .iter()
            .find(|(_, row)| u64::from(row.id()) == id)?;
        let reads = KnownTokens {
            own: true,
            ..KnownTokens::of_faces(row.key().asked(), row.links())
        };
        let mut known: Vec<(u64, String)> = Vec::new();
        let mut seen = alloc::collections::BTreeSet::new();
        let mut cursor = registry::HistoryCursor::START;
        let keys = LentKeys::from(self.keys);
        while let Some(key) =
            registry::next_known_token(&self.app, &self.faces, &keys, reads, &mut cursor)
        {
            if seen.insert(key) {
                known.push((cursor.token_id(), key.to_owned()));
            }
        }
        Some(known.into_iter())
    }
}

/// The links a token on `key` is still said over once one was taken out of a face's rows because
/// the node that declared it was lost, beside the `holders` its caller counts: a face's one peer
/// lost with its link (`Session::hand_lost_tokens`), a group's member with its lease or its Close
/// (`DirectSink::retract_rows`), or a member so lost that is heard again (`TokenNews`). The token `news` tells of, of the face at `at`, is none
/// of them. A key is alive while one node says it, whichever it is, as
/// zenoh's tables tell a key's end at a face's close only where no face holds a token on it
/// (`zenoh/src/net/routing/dispatcher/face.rs` @
/// `.filter(|hat| hat.remote_tokens_of(ctx.tables, &res))`). A node that starts again is another
/// node on the same key, and its new link stands before its old one ends, whichever of the two
/// ends dialled either. A subscriber limited to a set of links hears the nodes behind those alone,
/// so which of the links it hears is asked for each subscriber (`KeyHolders::reach`). Read under
/// the hold that took the token: a row of another member of the group counts, and one whose own
/// retraction is owed, so of nodes that all went, on whichever threads, the hold that takes the
/// last row finds none and tells the key gone. The rows on the key alone are read
/// ([`registry::tokens_on`]), and none where the news says that no other is on it
/// (`TokenNews::said_alone`).
// Out of line: the walk of the faces is made at a loss alone, by a body its caller's frame would
// otherwise carry through every callback it makes.
#[cfg(all(feature = "liveliness", wz_counts_others))]
#[inline(never)]
pub(super) fn still_said<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &EngineState<L, C, Abi>,
    news: &TokenNews,
    at: usize,
    mut holders: KeyHolders,
) -> KeyHolders {
    if news.said_alone() {
        return holders;
    }
    let said = news.sample();
    // SAFETY: the session's state is borrowed for the whole of this, and no row is written meanwhile.
    for token in unsafe { registry::tokens_on(&LentKeys::from(core.keys), said.keyexpr) } {
        let TokenRow::Peer {
            face,
            id,
            gone: false,
        } = token
        else {
            continue;
        };
        if (face, id) != (at, said.token_id) {
            if let Some(place) = core.faces.get(face) {
                holders.hold(link_sets::face_link(&place.row));
            }
        }
    }
    holders
}

/// Have each other token on the key of the one `news` says is over, the face at `at`'s, be held by
/// those that one was told to (`TableViewMut::tell_for`): the key is told gone to none of them while
/// another says it (`still_said`), and one no word confirms ends for those alone that hold it.
#[cfg(all(feature = "liveliness", feature = "group", wz_counts_others))]
#[cold]
#[inline(never)]
pub(super) fn left_on_key<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &mut EngineState<L, C, Abi>,
    news: &TokenNews,
    at: usize,
) {
    let said = news.sample();
    if news.said_alone() || said.kind != LivelinessSampleKind::Delete {
        return;
    }
    let mut passed = 0;
    loop {
        // SAFETY: the session's state is borrowed for the whole of the walk, which ends before the row
        // it found is written.
        let left = unsafe { registry::tokens_on(&LentKeys::from(core.keys), said.keyexpr) }
            .filter_map(|token| match token {
                TokenRow::Peer {
                    face,
                    id,
                    gone: false,
                } if (face, id) != (at, said.token_id) => Some((face, id)),
                _ => None,
            })
            .nth(passed);
        let Some((face, id)) = left else {
            return;
        };
        if let Some(place) = core.faces.get_mut(face) {
            (place.row.peer.tokens_mut()).tell_for(id, said.keyexpr, news);
        }
        passed = passed.saturating_add(1);
    }
}

/// The other links the node that declared the token `news` tells of, read over the face at place
/// `at`, tells the same token over: a node held by two links, each dialled by one of the two nodes, or by a link and a
/// group, tells each of its tokens over both under the one id it gave it, and
/// zenoh-pico keeps a session's remote tokens by that id alone, a repeat telling nothing
/// (`vendor/zenoh-pico/src/session/liveliness.c` @
/// `const _z_keyexpr_t *pkeyexpr = _z_keyexpr_intmap_get(&zn->_remote_tokens, id);`). A token that
/// comes is news to the rows that hear none of these; one its node takes back it takes back
/// everywhere, so its rows over them say nothing from here on (`TableViewMut::take_back`), and its
/// going is news once to each row that hears any.
// Out of line: a token whose key nothing else holds, which nearly every one is, ends at the count.
#[cfg(all(feature = "liveliness", wz_counts_others))]
#[inline(never)]
pub(super) fn said_by_node<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &mut EngineState<L, C, Abi>,
    at: usize,
    news: &TokenNews,
) -> KeyHolders {
    let mut links = KeyHolders::default();
    if news.said_alone() {
        return links;
    }
    let said = news.sample();
    let taken_back = said.kind == LivelinessSampleKind::Delete;
    let token = core.faces.said_token((at, said.token_id));
    for other in 0..core.faces.places() {
        let Some(id) = core.faces.token_beside(&token, other) else {
            continue;
        };
        let Some(place) = core.faces.get_mut(other) else {
            continue;
        };
        let stood = if taken_back {
            place.row.peer.tokens_mut().take_back(id, said.keyexpr)
        } else {
            // Told there, whether or not its node is known to say it still.
            let row = place.row.peer.tokens().said_on(id, said.keyexpr);
            row.is_some_and(|row| !row.is_gone())
        };
        if stood {
            links.hold(link_sets::face_link(&place.row));
        }
    }
    links
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// The room of the calls a read pins keeps each as its row's one pointer.
    pub(super) const CALL_HELD: () = assert!(
        core::mem::size_of::<
            wz_session_core::row_callback::RowCall<
                wz_session_core::session_tables::SubscriberCallback<CoopRows<Abi>>,
            >,
        >() == core::mem::size_of::<usize>(),
        "a pinned call is its row's one pointer"
    );

    /// Hand the tokens a lost link's peer declared to the liveliness subscribers, a token at a
    /// time in ascending id, each taken under the session's lock and handed to each row it reaches
    /// once the lock is let go of ([`Self::hand_peer_token`]). A session the loss ended is owed
    /// them too: they are taken whether it is open or closed. A row that hears a link a token on
    /// the key is still said over is told nothing of it (`still_said`).
    #[cfg(feature = "liveliness")]
    #[inline(always)]
    pub(super) fn hand_lost_tokens(&self) {
        self.hand_gone_tokens(None);
    }

    /// Hand the liveliness subscribers the tokens of the face at `at` nothing its peer said tells of, as
    /// [`Self::hand_lost_tokens`] hands a lost link's: with `turned`, those of the group's member tagged by
    /// its first as ones that are gone, as the member is silent past its lease, or are there again, where
    /// the second is `true`, as it goes on in the life it said them in; with none, those its peer did not
    /// say again as it answered an ask for all it declares, the link having lost their retractions.
    #[cfg(feature = "liveliness")]
    #[inline(always)]
    pub(super) fn hand_untold_tokens(&self, at: usize, turned: Option<(u64, bool)>) {
        self.hand_gone_tokens(Some((at, turned)));
    }

    /// Hand the liveliness subscribers the tokens that are gone, or there again, with no word of theirs:
    /// those [`Self::hand_untold_tokens`] says `of` a face, of an open session alone, or those of the lost
    /// links ([`Self::hand_lost_tokens`]).
    #[cfg(feature = "liveliness")]
    #[inline(never)]
    fn hand_gone_tokens(&self, of: Option<(usize, Option<(u64, bool)>)>) {
        let mut news = TokenNews::default();
        let mut after = None;
        loop {
            let mut held = match of {
                None => LiveCore::of(self.lock()),
                Some(_) => match self.live() {
                    Some(held) => held,
                    None => return,
                },
            };
            let_go_news(&held, &mut news);
            let core = &mut held.0;
            let taken = match of {
                None => core
                    .departed
                    .take_lost_token(&core.matching, &mut core.faces, &mut news)
                    .map(|at| (at, true)),
                Some((at, turned)) => {
                    news.read_after(tables(&core.app).last_entity_id());
                    #[cfg(not(feature = "group"))]
                    let _ = turned;
                    core.faces.get_mut(at).and_then(|place| {
                        let mut tokens = place.row.peer.tokens_mut();
                        let taken = match turned {
                            #[cfg(feature = "group")]
                            Some(turned) => tokens.take_turned(turned, &mut news, after),
                            _ => (tokens.take_unheard(&mut news, after))
                                .then(|| (news.sample().token_id, true)),
                        };
                        taken.map(|(id, told)| {
                            after = Some(id);
                            core.matching.wrote();
                            (at, told)
                        })
                    })
                }
            };
            let Some((at, told)) = taken else {
                // Every token handed: the places departed faces kept for theirs go.
                #[cfg(feature = "listen")]
                if of.is_none() {
                    core.let_go_retracted();
                }
                return;
            };
            if told {
                self.hand_unsaid_token(held, &news, at);
            }
        }
    }

    /// Hand `news` of a token that went, or is there again, under `held` with no word of its node
    /// over the link of the face at `at`: nothing of one on a key another link says it over.
    #[cfg(feature = "liveliness")]
    #[inline]
    fn hand_unsaid_token(&self, mut held: LiveCore<'_, L, C, Abi>, news: &TokenNews, at: usize) {
        let core = &mut held.0;
        #[cfg(feature = "liveliness-by-key")]
        let holders = core.news_holders(news, at);
        #[cfg(not(feature = "liveliness-by-key"))]
        let holders = KeyHolders::default();
        #[cfg(wz_counts_others)]
        let holders = still_said(core, news, at, holders);
        #[cfg(all(feature = "group", wz_counts_others))]
        left_on_key(core, news, at);
        #[cfg(not(wz_counts_others))]
        let _ = (core, at);
        // Every row hears every link in a build that keeps no set.
        #[cfg(not(feature = "link-sets"))]
        if holders.any() {
            return;
        }
        self.hand_peer_token(
            held,
            news,
            #[cfg(any(feature = "liveliness-by-key", feature = "link-sets"))]
            holders,
            #[cfg(feature = "link-sets")]
            false,
            #[cfg(feature = "advanced")]
            false,
            true,
        );
    }

    /// Hand the peer token `news` tells of to each liveliness subscriber it reaches, by the one
    /// pinned walk a sample takes ([`Self::pin_and_call`]): every row it reaches is pinned under
    /// `held`, the hold that bound the token or let go of it, and handed the token after it, so a
    /// row a callback declares is handed the next token and not this one. A walk that fills its
    /// room is pinned again under a hold of its own, which a closed session refuses unless
    /// `past_close`: the retractions of a link whose loss ended the session. A row that hears the key alive
    /// through one of `holders` is passed over (`EngineState::key_holders`, `still_said`), or, where
    /// the token goes over them too (`along`), hears it as over its own link (`said_by_node`).
    ///
    /// `missed` hands a token the face's rows refused, to the column alone of each row it reaches.
    // Out of line: the caller that reads a token (`DirectSink::declare_token`) dispatches it before
    // it is handed, and that chain of calls is not to carry the places of this one.
    #[cfg(feature = "liveliness")]
    #[inline(never)]
    pub(super) fn hand_peer_token(
        &self,
        held: LiveCore<'_, L, C, Abi>,
        news: &TokenNews,
        #[cfg(any(feature = "liveliness-by-key", feature = "link-sets"))] holders: KeyHolders,
        #[cfg(feature = "link-sets")] along: bool,
        #[cfg(feature = "advanced")] missed: bool,
        past_close: bool,
    ) {
        let sample = news.sample();
        let fan = PinnedFanOut::token(sample.keyexpr, news.historical()).through(news.face_link());
        #[cfg(feature = "group")]
        let fan = fan.came_after(news.came()).told_to(news.audience());
        #[cfg(all(feature = "liveliness-by-key", not(feature = "link-sets")))]
        let fan = fan.beside(holders);
        #[cfg(feature = "link-sets")]
        let fan = if along {
            fan.along(holders)
        } else {
            fan.beside(holders)
        };
        let mut fan = fan;
        #[cfg(feature = "advanced")]
        let walk = if missed {
            Walk::TokenMissed(sample, &mut fan)
        } else {
            Walk::Token(sample, Some(&mut fan), news.answers())
        };
        #[cfg(not(feature = "advanced"))]
        let walk = Walk::Token(sample, Some(&mut fan), news.answers());
        self.pin_and_call(held, walk, past_close);
    }

    /// Hand the session's own `token` on `key`, declared or retracted on this thread as `kind`
    /// says, to each of its own liveliness subscribers it reaches, by the walk a peer's token takes
    /// ([`Self::hand_peer_token`]), behind no link, so every subscriber's links admit it: zenoh's
    /// session hears its own token back from its tables as it hears a peer's
    /// (`zenoh/src/api/session.rs` @ `zenoh_protocol::network::DeclareBody::DeclareToken(m) => {`),
    /// in a session whose ABI tells them (`CoopConfig::liveliness_to_self`). A closed session tells
    /// nobody, and in a session told of keys a row that hears the key alive through another of its
    /// holders is passed over. A session with a router
    /// counts its own tokens with the router's instead (`Self::counts_own_token`).
    // Out of line: the declaration of every kind and the undeclaration each inlined its walk.
    #[cfg(feature = "liveliness-to-self")]
    #[inline(never)]
    pub(super) fn hand_own_token(&self, kind: LivelinessSampleKind, key: &str, token: OwnToken) {
        let sample = LivelinessSample {
            kind,
            keyexpr: key,
            token_id: token.id,
        };
        let mut fan = PinnedFanOut::token(sample.keyexpr, false).own();
        #[cfg(feature = "liveliness-by-key")]
        {
            fan = fan.beside(token.holders);
        }
        // The hold that declared the token is let go of, so a subscriber declared since found it
        // standing. A retraction is told to every row that stands.
        if let (LivelinessSampleKind::Put, Ok(id)) =
            (sample.kind, EntityId::try_from(sample.token_id))
        {
            fan = fan.declared_as(id);
        }
        let Some(held) = self.live() else {
            return;
        };
        self.pin_and_call(held, Walk::Token(sample, Some(&mut fan), false), false);
    }

    /// Hand the tokens the session already knows to the liveliness subscriber `handle` names, the
    /// history its declaration with history is owed, on this thread by one walk of the one
    /// hand-out every sample and token takes ([`Self::pin_and_call`], [`Walk::History`]): each
    /// pin copies the next token's key into the walk's buffer under the session's lock and begins
    /// a call on the row, the lock is let go of and the call made, and the next pin looks from
    /// where the last stood. A session closed meanwhile, or the subscriber undeclared, hands no
    /// more; a row whose last call one of these was is let go of as that call ends.
    ///
    /// `known` is the history of a session told of keys (`EngineState::known_keys`), read as the
    /// subscriber was declared; none has each pin read the tokens as they are then.
    // Out of line: the walk holds a key's whole text, which would stand on the stack under the
    // writes of every kind's declaration.
    #[cfg(feature = "liveliness")]
    #[inline(never)]
    pub(super) fn tell_history(
        &self,
        handle: LivelinessSubscriberHandle,
        #[cfg(feature = "liveliness-by-key")] known: Option<KnownKeys>,
    ) {
        const {
            assert!(
                wz_session_core::session_tables::PINNED_ROWS > 0,
                "a history's token is handed by a call pinned in the room of every pin"
            );
        }
        let Some(held) = self.live() else {
            return;
        };
        let mut history = HistoryWalk::new(handle);
        #[cfg(feature = "liveliness-by-key")]
        {
            history.known = known;
        }
        self.pin_and_call(held, Walk::History(&mut history), false);
    }

    /// Pin under `held`, into `calls`, the call of the next token `history` owes its subscriber,
    /// the token's key copied into the walk's buffer so no lock is held while it is handed:
    /// whether the history has none left (the subscriber undeclared, or every token handed).
    #[cfg(feature = "liveliness")]
    fn pin_history(
        &self,
        held: &LiveCore<'_, L, C, Abi>,
        history: &mut HistoryWalk,
        calls: &mut PinnedSubscribers<CoopRows<Abi>>,
    ) -> bool {
        let core = &held.0;
        let keys = LentKeys::from(core.keys);
        history.walk.let_go(&keys);
        let tables = tables(&core.app);
        let Some(row) = tables.liveliness_subscribers().get(history.handle) else {
            return true;
        };
        let step = |walk: &mut registry::KnownWalk| {
            // The ids are handed out in order, so the one before the subscriber's own was the last
            // one as the tokens it found standing were bound.
            let reads = KnownTokens {
                given: row.id().saturating_sub(1),
                #[cfg(feature = "liveliness-to-self")]
                own: core.engine.config.liveliness_to_self.is_some(),
                ..KnownTokens::of_faces(row.key().asked(), row.links())
            };
            walk.step(&core.app, &core.faces, &keys, reads)
        };
        #[cfg(not(feature = "liveliness-by-key"))]
        let read = step(&mut history.walk);
        #[cfg(feature = "liveliness-by-key")]
        let read = match history.known.as_mut() {
            // A key let go of since it was read was told gone already.
            Some(known) => known
                .find(|(_, key)| core.key_holders(key, None, false).reach(RowLinks::ANY))
                .is_some_and(|(token_id, key)| history.walk.take(&keys, token_id, &key)),
            None => step(&mut history.walk),
        };
        if !read {
            return true;
        }
        let Some(call) = tables.begin_entity(wz_session_core::session_tables::DeclaredRow::of(
            history.handle,
        )) else {
            history.walk.let_go(&keys);
            return true;
        };
        // The room was emptied by the last hand-out, and holds a call at least.
        calls.put(call).is_err()
    }

    /// Pin under `held` every subscriber `walk`'s fan reaches, a call begun on each, let the lock
    /// go and make the calls in the table's order with what `walk` hands
    /// ([`Self::call_pinned`]): how many subscribers were handed a sample.
    // Written into each producer that pins under its own hold (a Push, a put of the session's own,
    // a peer token, a verdict): it makes the room of the calls and no more.
    #[inline(always)]
    pub(super) fn pin_and_call(
        &self,
        held: LiveCore<'_, L, C, Abi>,
        mut walk: Walk,
        past_close: bool,
    ) -> usize {
        let mut calls = PinnedSubscribers::<CoopRows<Abi>>::new();
        self.call_pinned(&mut calls, FirstPin::Under(held), &mut walk, past_close)
    }

    /// Make `call`, begun on a matching listener's row by the hold that declared it, with that hold let
    /// go of and the status it is told, `matching`; then the calls of the other listeners that hold
    /// left owed (`more`), and what the listener is owed by a move while its call ran, as after each
    /// call of a verdict's walk ([`Self::call_pinned`]).
    #[inline(always)]
    pub(super) fn call_listener(
        &self,
        call: wz_session_core::row_callback::RowCall<
            wz_session_core::session_tables::SubscriberCallback<CoopRows<Abi>>,
        >,
        matching: bool,
        more: bool,
    ) {
        let mut calls = PinnedSubscribers::<CoopRows<Abi>>::new();
        let kept = calls.put(call).is_ok();
        debug_assert!(kept, "an empty room holds a call");
        self.call_pinned(
            &mut calls,
            FirstPin::Made(!more),
            &mut Walk::Verdict(matching),
            false,
        );
    }

    /// Pin under `held`, into `calls`, the rows `walk` reaches from where it stands. Whether the
    /// walk reached the table's end; a walk of the rows it names alone (a routed token's) pins none
    /// and has none left, and a history's pins its next token.
    pub(super) fn pin_walk(
        &self,
        held: &mut LiveCore<'_, L, C, Abi>,
        walk: &mut Walk,
        calls: &mut PinnedSubscribers<CoopRows<Abi>>,
    ) -> bool {
        let reach = match walk {
            #[cfg(wz_hands_samples)]
            Walk::Sample(_, fan) => PinReach::Fan(fan),
            #[cfg(feature = "liveliness")]
            Walk::Token(_, Some(fan), _) => PinReach::Fan(fan),
            #[cfg(feature = "liveliness")]
            Walk::Token(_, None, _) => return true,
            #[cfg(all(feature = "liveliness", feature = "advanced"))]
            Walk::TokenMissed(_, fan) => PinReach::Fan(fan),
            #[cfg(feature = "liveliness")]
            Walk::History(history) => return self.pin_history(held, history, calls),
            Walk::Verdict(matching) => {
                #[cfg(test)]
                self.takes.verdict_pins.fetch_add(1, Ordering::Relaxed);
                PinReach::Verdict {
                    now: matching,
                    taken: false,
                    more: false,
                }
            }
        };
        self.pin_reach(held, reach, calls)
    }

    /// Pin under `held`, into `calls`, the queryables `query` reaches from where its walk stands, as
    /// [`Self::pin_walk`] pins the rows of a record's: whether it reached the table's end. The pin
    /// takes no hold of the query's Final: the query arrived, or it would not be walked, and its
    /// arrival holds the Final until its dispatch lets go of it.
    #[cfg(feature = "queryable")]
    #[inline(always)]
    pub(super) fn pin_query(
        &self,
        held: &mut LiveCore<'_, L, C, Abi>,
        query: &mut PinnedQuery<'_>,
        calls: &mut PinnedSubscribers<CoopRows<Abi>>,
    ) -> bool {
        self.pin_reach(held, PinReach::Query(query), calls)
    }

    // One pin for every record and query, so the one body begins every kind's call.
    fn pin_reach(
        &self,
        held: &mut LiveCore<'_, L, C, Abi>,
        reach: PinReach<'_, '_>,
        calls: &mut PinnedSubscribers<CoopRows<Abi>>,
    ) -> bool {
        tables_mut(&mut held.0.app).pin(reach, calls, |row| row.begin())
    }

    /// Make the calls one pin of the one table of entities began in `calls`, with no lock held, in
    /// the table's order, handing each what `walk` hands: a sample to a subscriber's, a token to
    /// a liveliness subscriber's. How many subscribers were handed a sample. As zenoh-pico's
    /// delivery takes the subscriptions a key reaches under its lock and calls each of them after
    /// it (`vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_get_infos` and
    /// `_z_trigger_subscriptions_impl`), a row a callback declares is handed the next record and
    /// not this one, and one a callback undeclares keeps its slot until its call here ended and is
    /// let go of then with no lock held. A subscriber undeclared meanwhile is still handed the
    /// sample; a liveliness subscriber is not handed the token, as no call follows its
    /// undeclaration (`Session::tell_token`). A callback that closes the session leaves the rows
    /// after its own unhanded, unless `past_close`.
    /// `first` is that pin, made by the caller or left to this body under the caller's hold; one
    /// that did not reach the table's end is taken up again where it stopped, by `walk`
    /// ([`Self::pin_walk`]), and so is the walk of a verdict that moved while its listener's call
    /// ran ([`CallEnd::Again`]).
    ///
    /// The one hand-out of the engine's subscribers, whatever the source (a
    /// Push read where its frame lies or under a group's hold, its owned projection, a put of the
    /// session's own, a peer's token, a history's replay), as zenoh-pico's
    /// `_z_trigger_subscriptions_impl` is its one: out of line, so each source's frame holds its
    /// own read and no copy of the calls. A query's calls are made in the frame its parts lie in
    /// (`Self::call_queryables`), by the same loop ([`Self::make_calls`]). A get pins no row, and
    /// its call is made by `Self::call_get`.
    #[inline(never)]
    pub(super) fn call_pinned(
        &self,
        // Borrowed where its pinner made it: the room is never moved, so no copy of the build's
        // length of calls is made on the way (R4800).
        calls: &mut PinnedSubscribers<CoopRows<Abi>>,
        first: FirstPin<'_, L, C, Abi>,
        // Borrowed as well: its caller's frame lies under every call, and would hold a copy beside it.
        walk: &mut Walk,
        past_close: bool,
    ) -> usize {
        const { Self::CALL_HELD };
        // Only a lost link's token retractions are handed past the session's end, so a build
        // without liveliness walks no row past it and keeps no such path.
        let past_close = cfg!(feature = "liveliness") && past_close;
        // The lock is let go of here, before the sample is judged and any call is made.
        let whole = match first {
            FirstPin::Under(mut held) => self.pin_walk(&mut held, walk, calls),
            FirstPin::Made(whole) => whole,
        };
        #[cfg(wz_hands_samples)]
        let mut reached: usize = 0;
        #[cfg(not(wz_hands_samples))]
        let reached: usize = 0;
        // Judged once here, before the first call, so every subscriber the key reaches reads the
        // one verdict and no frame is judged again as a second frame.
        #[cfg(all(feature = "sample-verdict", wz_hands_samples))]
        let verdict = match (&*walk, &self.sample_judge) {
            (Walk::Sample(sample, _), Some(judge)) => judge.0.judge(sample),
            _ => None,
        };
        self.make_calls(
            calls,
            whole,
            past_close,
            walk,
            |entity, walk, last| {
                #[cfg(not(all(feature = "transport-shm", wz_hands_samples)))]
                let _ = last;
                #[cfg(wz_hands_news)]
                let open = past_close || self.shut().is_none();
                // Each arm reads its kind's record off the row once.
                match entity.callback() {
                    Listener::Samples(row) => {
                        #[cfg(not(wz_hands_samples))]
                        let _ = row;
                        #[cfg(wz_hands_samples)]
                        if let (true, &Walk::Sample(sample, _)) = (open, &*walk) {
                            #[cfg(feature = "sample-verdict")]
                            let judged;
                            #[cfg(feature = "sample-verdict")]
                            let sample = match &verdict {
                                Some(verdict) => {
                                    judged = SampleRef {
                                        verdict: Some(verdict),
                                        ..*sample
                                    };
                                    &judged
                                }
                                None => sample,
                            };
                            #[cfg(feature = "transport-shm")]
                            let told;
                            #[cfg(feature = "transport-shm")]
                            let sample = if last {
                                told = SampleRef {
                                    last_call: sample.last_call.made(),
                                    ..*sample
                                };
                                &told
                            } else {
                                sample
                            };
                            self.hand_subscriber(entity, row, sample);
                            reached = reached.saturating_add(1);
                        }
                    }
                    #[cfg(feature = "liveliness")]
                    Listener::Tokens(row) => match (open, &*walk) {
                        (true, &Walk::Token(sample, _, stood)) => {
                            self.tell_token(row, entity.retired(), sample, stood);
                        }
                        #[cfg(feature = "advanced")]
                        (true, &Walk::TokenMissed(sample, _)) => {
                            self.tell_missed_token(row, entity.retired(), sample);
                        }
                        (true, Walk::History(history)) => {
                            self.tell_token(row, entity.retired(), history.sample(), true);
                        }
                        _ => {}
                    },
                    // Only a verdict's walk pins a matching listener's row.
                    Listener::Matching(listener) => {
                        #[cfg(wz_walks_records)]
                        if let Walk::Verdict(matching) = *walk {
                            MatchingCallback::tell(&listener.callback().sink, matching);
                        }
                        // The verdict's walk is the build's one walk.
                        #[cfg(not(wz_walks_records))]
                        let Walk::Verdict(matching) = *walk;
                        #[cfg(not(wz_walks_records))]
                        MatchingCallback::tell(&listener.callback().sink, matching);
                    }
                    // A token's row begins no call, a queryable's is pinned by no walk of these,
                    // and a build keeps no call of a kind it holds no row of.
                    #[allow(unreachable_patterns)]
                    _ => {}
                }
            },
            |held, walk, calls| self.pin_walk(held, walk, calls),
            |walk| self.met_none(walk),
        );
        #[cfg(test)]
        self.takes
            .pinned_calls
            .fetch_add(reached, Ordering::Relaxed);
        reached
    }

    /// The walk `walk` met no row. A peer's message on a text that is no key expression was heard by
    /// nobody for that, whatever the session's subscribers ask for, so it is counted among those the
    /// session received and let go of; one on a key nobody asks for is no loss.
    #[cold]
    #[inline(never)]
    fn met_none(&self, walk: &Walk) {
        #[cfg(wz_hands_samples)]
        if let Walk::Sample(sample, fan) = walk {
            if super::dropped::COUNTED
                && fan.is_a_peers_first_copy()
                && !wz_session_core::keyexpr_canon::spells_a_key(sample.keyexpr)
            {
                if let Some(mut live) = self.live() {
                    super::dropped::count(&mut live.0);
                }
            }
        }
        #[cfg(not(wz_hands_samples))]
        let _ = walk;
    }

    /// Make the calls begun in `calls`, in the table's order and with no lock held: each is `tell`
    /// of its row and of `walk`, what is handed, and is ended as it returns. Where the pin that
    /// began them did not reach the table's end (`whole`), or a row was owed another call while its
    /// own ran, `pin` takes the walk up again under a hold of its own (`Self::pin_hold`), until one
    /// reached it.
    ///
    /// A call stays in the room while it is made, so a panic that unwinds out of one leaves every
    /// call begun and not ended where `CallsLeft` ends it.
    ///
    /// `tell` is told whether its call is the walk's last (`LastOfWalk`): the pin reached the table's
    /// end and no other call it began is left. A row owed another call (`Ended::Again`) has the walk
    /// pinned again after it, which no walk of a sample is: only a matching listener's row is owed one.
    ///
    /// `none` is told of a walk that met no row at all.
    // Written into each of its callers, whose frame is then the one frame under every callback.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn make_calls<W>(
        &self,
        calls: &mut PinnedSubscribers<CoopRows<Abi>>,
        mut whole: bool,
        past_close: bool,
        walk: &mut W,
        mut tell: impl FnMut(
            &wz_session_core::session_tables::SubscriberCallback<CoopRows<Abi>>,
            &mut W,
            LastOfWalk,
        ),
        pin: impl Fn(
            &mut LiveCore<'_, L, C, Abi>,
            &mut W,
            &mut PinnedSubscribers<CoopRows<Abi>>,
        ) -> bool,
        none: impl Fn(&W),
    ) {
        #[cfg(test)]
        self.takes.hand_outs.fetch_add(1, Ordering::Relaxed);
        // No delivery where no call is to be made: the session's close waits for each, so a thread
        // stopped in one that hands nobody a thing would hold it. A pin that stopped short of the
        // table's end filled the room, so a walk that met no row is one that pinned none here.
        if whole && calls.is_empty() {
            return none(walk);
        }
        // A read a callback makes reads nothing, so no record is handed out inside another's call.
        self.deliveries.within(|| {
            #[cfg(test)]
            self.takes.hand_outs_in.fetch_add(1, Ordering::Relaxed);
            let mut left = CallsLeft {
                session: self,
                calls,
            };
            loop {
                // Pinned in the table's order, and made in it.
                while let Some(call) = left.calls.first() {
                    #[cfg(feature = "transport-shm")]
                    let last: LastOfWalk = whole && left.calls.len() == 1;
                    #[cfg(not(feature = "transport-shm"))]
                    let last = LastOfWalk::default();
                    // SAFETY: the call was begun on its row by the pin, which lies where it began
                    // until this call ended; nothing writes a row's record after it is declared.
                    tell(unsafe { call.row() }, walk, last);
                    // Owed another call while this one ran: the walk that passed the row over
                    // left it to this one.
                    if left.end_first() == Some(Ended::Again) {
                        whole = false;
                    }
                }
                if whole {
                    break;
                }
                // The room holds a chunk of rows: the walk is pinned again from where it stopped,
                // fenced at its first stop, so it reaches the rows that pin saw.
                let Some(mut held) = self.pin_hold(past_close) else {
                    break;
                };
                whole = pin(&mut held, walk, left.calls);
            }
            // Every call was ended as it returned, so the room holds none to end.
            core::mem::forget(left);
        });
    }

    /// Make the call of a get's row `hand` carries, begun on it as the reply was admitted, with no lock
    /// held, and end it: a get retired while the call ran is let go of as its last call ends, and one
    /// that ended while it ran is handed its end then. A get that left the tables is called through the
    /// callback its row left, no call of it running. It pins no row, so a reply
    /// admitted inside another walk's call, whose room is full, reaches its get all the same. A
    /// panic that unwinds out of the call leaves its end to `GetLeft`.
    #[cfg(feature = "query")]
    #[cfg_attr(wz_leaves_answers, inline(always))]
    #[cfg_attr(not(wz_leaves_answers), inline(never))]
    pub(super) fn call_get(&self, hand: GetHand<'_, '_, Abi>) {
        if let Some(call) = self.hand_get(hand) {
            self.get_call_ended(call.end());
        }
    }

    /// [`Self::call_get`] of a reply a link's read brought, the step that read it holding the link.
    #[cfg(feature = "query")]
    #[inline(always)]
    pub(super) fn call_from_link(&self, reply: &ReplyRef<'_>, call: GetCall<Abi>) {
        #[cfg(wz_leaves_answers)]
        if let Some(call) = self.hand_get(GetHand::Reply(reply, call)) {
            self.link_call_ended(call.end());
        }
        #[cfg(not(wz_leaves_answers))]
        self.call_get(GetHand::Reply(reply, call));
    }

    /// Make the call `hand` carries ([`Self::call_get`]), and give it back to be ended: the one body
    /// of every get's call, whatever the source (a peer's reply, the session's own answer, a token told
    /// to a snapshot, a get's end).
    // Out of line, as `Self::call_pinned`: each source's frame holds its own read and no room of the
    // call, and a subscriber's or a queryable's callback runs over none of it.
    #[cfg(feature = "query")]
    #[cfg_attr(wz_leaves_answers, inline(never))]
    #[cfg_attr(not(wz_leaves_answers), inline(always))]
    pub(super) fn hand_get(&self, hand: GetHand<'_, '_, Abi>) -> Option<GetCall<Abi>> {
        #[cfg(test)]
        self.takes.hand_outs.fetch_add(1, Ordering::Relaxed);
        match hand {
            GetHand::Reply(reply, call) => {
                let left = GetLeft::new(self, Some(call));
                self.deliveries.within(|| {
                    if let Some(call) = &left.call {
                        call.hand(reply);
                    }
                });
                left.made()
            }
            GetHand::Ended {
                taken,
                #[cfg(feature = "advanced")]
                nodes,
            } => {
                if let Some(callback) = &taken.callback {
                    self.deliveries.within(|| {
                        get::hand_ended::<Abi>(taken, callback);
                        #[cfg(feature = "advanced")]
                        if taken.left_legs() && callback.reply().owned_context().is_some() {
                            self.tell_legs(taken, callback, nodes);
                        }
                    });
                }
                // The callback its row left is dropped here, with no lock held.
                drop(taken.callback.take());
                None
            }
        }
    }

    /// Tell the column whose get `taken` is of its end with the legs left of it, each as it stands as it
    /// is told: a node whose link had no room for the get, which has some since but where the get's time
    /// passed first, one that answered nothing, or one reached no more, whose place may be another's that
    /// came past the `nodes` the session had come to as the get was taken. A group's leg is told of each
    /// member that owes it (`Self::member_left`); the router's names no node.
    #[cfg(all(feature = "advanced", feature = "query"))]
    #[cold]
    #[inline(never)]
    fn tell_legs(&self, taken: &TakenGet<Abi>, callback: &GetLatched<Abi>, nodes: u32) {
        use wz_capi_port::LegLeft;
        let mut from = 0;
        #[cfg(feature = "group")]
        let mut members = MembersLeft::default();
        let mut next = || {
            let (asked, unasked) = (taken.asked.next_owed(from), taken.unasked.next_owed(from));
            let at = match (asked, unasked) {
                (Some(asked), Some(unasked)) => asked.min(unasked),
                (at, None) | (None, at) => at?,
            };
            #[cfg(feature = "group")]
            if at < registry::LEG_PLACES && taken.asked.group_finals(at) != 0 {
                let (leg, last) = self.member_left(taken, at, nodes, &mut members);
                if last {
                    members = MembersLeft::default();
                    from = at.saturating_add(1);
                }
                return Some(leg);
            }
            from = at.saturating_add(1);
            #[cfg(any(feature = "local-queryable", wz_own_snapshot))]
            if at == registry::LOCAL_PLACE {
                return Some(LegLeft::Silent(named(Some(self.zid))));
            }
            if at >= registry::LEG_PLACES {
                return Some(LegLeft::Silent(None));
            }
            let Some(peer) = self.peer_since(at, nodes) else {
                return Some(LegLeft::Gone);
            };
            #[cfg(wz_asks_again)]
            if unasked == Some(at) {
                let roomed = taken.end != GetFate::TimedOut || self.has_room(at);
                let leg = if roomed {
                    LegLeft::Unasked
                } else {
                    LegLeft::Full
                };
                return Some(leg(named(peer)));
            }
            Some(LegLeft::Silent(named(peer)))
        };
        (callback.reply()).tell_end(wz_capi_port::LegsLeft::new(&mut next));
    }

    /// The next, past those `told` of, of what the Finals the group at place `at` owed `taken` leave, and
    /// whether it is the last: each member that owes one, once however many addresses it stands at, then
    /// once what is owed by none that stands: gone, or not to be told apart from one that answered or
    /// came past the `nodes` the session had come to as the get was taken.
    #[cfg(all(feature = "advanced", feature = "query", feature = "group"))]
    fn member_left(
        &self,
        taken: &TakenGet<Abi>,
        at: usize,
        nodes: u32,
        told: &mut MembersLeft,
    ) -> (wz_capi_port::LegLeft, bool) {
        use wz_capi_port::LegLeft;
        let Some(held) = (self.live()).filter(|held| held.0.engine.get_room.nodes_came() == nodes)
        else {
            return (LegLeft::Silent(None), true);
        };
        let core = &held.0;
        let groups = groups_of(&core.faces);
        let group = groups
            .joins()
            .find(|group| group.at() == at && !group.has_ended());
        let owes = |row: usize, zid: &SessionZid| {
            taken.owes_member(at, group?.node_tag(row)?, zid.as_slice_apart())
        };
        let mut unclear = false;
        for (row, member) in group.iter().flat_map(|group| group.members()) {
            let Some(owes_it) = owes(row, &member.zid) else {
                unclear = true;
                continue;
            };
            // It says one Final, for every address it stands at (`ControlParts::member_said`), and is told
            // of at the first.
            let told_of = !owes_it
                || row < told.row
                || (group.iter().flat_map(|group| group.members()))
                    .any(|(other, of)| other < row && of.zid == member.zid);
            if !told_of {
                *told = MembersLeft {
                    row: row.saturating_add(1),
                    named: told.named.saturating_add(1),
                };
                let last = told.named >= taken.asked.group_finals(at);
                return (LegLeft::Silent(named(Some(member.zid))), last);
            }
        }
        let rest = if unclear {
            LegLeft::Silent(None)
        } else {
            LegLeft::Gone
        };
        (rest, true)
    }

    /// What the link of the face at place `at` says of its peer, while it is reached still and by the
    /// link it was as the session had come to reach `nodes` nodes.
    #[cfg(all(feature = "advanced", feature = "query"))]
    fn peer_since(&self, at: usize, nodes: u32) -> Option<Option<SessionZid>> {
        let held = self.live()?;
        let core = &held.0;
        let (_, place) = core.faces.placed().find(|(held, _)| *held == at)?;
        #[cfg(feature = "listen")]
        let came = place.facts.came(wz_capi_port::Comers::Later);
        #[cfg(not(feature = "listen"))]
        let came = core.engine.get_room.nodes_came();
        // The count wraps, so a node came after another where it is less than half of it on.
        let after = came.wrapping_sub(nodes);
        let stood = after == 0 || after > u32::MAX / 2;
        FaceRec::facts(place)
            .filter(|_| stood)
            .map(|facts| facts.peer)
    }

    /// Hand what waited for a call of a get that is over ([`Self::get_call_ended`]): the replies that
    /// came meanwhile, one in each call and its room given back after each, till none waits, then what
    /// a snapshot's issue left of the tokens the session knows (`Self::hand_a_snapshots_tokens`), and the
    /// ends left to follow them. A walk and no call within a call, so replies that keep coming take no
    /// more stack. An owner of the pool is marked blocked meanwhile, so the links it holds are read by
    /// another however long the calls stand; and past `CALLS_US` it leaves the rest owed to the pool
    /// and reads its links between, for every other owner may stand in a call of its own.
    #[cfg(feature = "query")]
    #[cold]
    #[inline(never)]
    pub(super) fn hand_what_waited(&self) {
        #[cfg(all(wz_leaves_answers, wz_owners))]
        let (mut blocked, began_us) = (None, self.owners_now_us());
        loop {
            while let Some(waited) = self.unreleased().and_then(|mut core| {
                let waited = tables_mut(&mut core.0.app).take_waiting();
                // Nothing waits: the call or the room is the line's.
                #[cfg(wz_leaves_answers)]
                if waited.is_none() {
                    self.tell_line(&mut core.0);
                }
                #[cfg(all(feature = "advanced", wz_leaves_answers))]
                if waited.is_none() {
                    core.0.engine.calls_over();
                }
                waited
            }) {
                #[cfg(all(wz_leaves_answers, wz_owners))]
                if blocked.is_none() {
                    blocked = self.pool().hand_on_here();
                }
                let rid = wz_session_core::session_tables::request_of(waited.handle);
                let left = GetLeft::new(self, Some(GetCall::<Abi>::new(waited.call)));
                self.deliveries.within(|| {
                    if let Some(call) = &left.call {
                        // SAFETY: the tables stand and keep their rows apart from themselves
                        // (`ROWS_STAY_APART`), and the rows of the chain are lent to this walk alone.
                        unsafe {
                            waited
                                .held
                                .each(|reply| call.hand(&reply.record(rid).in_its_last_call()))
                        };
                    }
                });
                // SAFETY: as above, and no row of the chain is read after.
                unsafe { waited.held.give_back() };
                #[cfg(wz_leaves_answers)]
                self.tell_left();
                // What came meanwhile is this walk's next.
                if let Some(end) = left.made().map(GetCall::end) {
                    if !matches!(end, CallEnd::Again) {
                        self.get_call_ended(end);
                    }
                }
                #[cfg(all(wz_leaves_answers, wz_owners))]
                if self.owe_waiting(began_us) {
                    return;
                }
            }
            // The tokens an issue left come behind the replies that wait.
            let handed = self.hand_a_snapshots_tokens(|| {
                #[cfg(all(wz_leaves_answers, wz_owners))]
                if blocked.is_none() {
                    blocked = self.pool().hand_on_here();
                }
            });
            if !handed {
                break;
            }
            #[cfg(all(wz_leaves_answers, wz_owners))]
            if self.owe_waiting(began_us) {
                return;
            }
        }
        self.end_left_gets();
    }

    /// Hand a snapshot whose issue left some of the tokens the session knows to the end of the call of it
    /// that ran (`SessionTables::leave_tokens`) those of them (`Self::hand_tokens_left`), `first` run
    /// before: whether one had any left.
    #[cfg(feature = "query")]
    #[inline(always)]
    fn hand_a_snapshots_tokens(&self, first: impl FnOnce()) -> bool {
        #[cfg(all(feature = "liveliness-get", wz_leaves_answers))]
        {
            let snapshot = (self.live()).and_then(|held| tables(&held.0.app).next_tokens_left());
            snapshot
                .map(|snapshot| {
                    first();
                    self.hand_tokens_left(snapshot);
                })
                .is_some()
        }
        #[cfg(not(all(feature = "liveliness-get", wz_leaves_answers)))]
        {
            let _ = first;
            false
        }
    }

    /// Hand `sample` to the subscriber `row`, the record of the row `entity` a call was begun on,
    /// with no lock held. A side row is walked through the column its route names, unless
    /// undeclared since, and a row whose callbacks share a machine through that machine. A plain
    /// row is handed the sample whether or not it was undeclared since its call was begun.
    #[inline(always)]
    #[cfg(wz_hands_samples)]
    pub(super) fn hand_subscriber(
        &self,
        entity: &wz_session_core::session_tables::SubscriberCallback<CoopRows<Abi>>,
        row: &SubscriberRow<Abi>,
        sample: &SampleRef<'_>,
    ) {
        #[cfg(feature = "advanced")]
        match row.sink.column_route() {
            Some(route) => {
                if !entity.retired() {
                    wz_capi_port::SessionApi::walk_column(
                        self,
                        route.row,
                        wz_capi_port::column::Entry::Side(route.side, sample),
                    );
                }
            }
            None if row.column().is_some() => {
                self.walk_turn(row, wz_capi_port::column::Entry::Sample(sample));
            }
            None => row.hand(sample),
        }
        #[cfg(not(feature = "advanced"))]
        {
            let _ = entity;
            row.hand(sample);
        }
    }

    /// The session's state for one pin of a walk: as [`Self::live`] hands it, `None` once the
    /// session is closed, or past the session's end when `past_close` (a build without liveliness
    /// hands nothing past it): the hold of a walk's pins after its first.
    fn pin_hold(&self, past_close: bool) -> Option<LiveCore<'_, L, C, Abi>> {
        if !(cfg!(feature = "liveliness") && past_close) {
            return self.live();
        }
        Some(LiveCore::of(self.lock()))
    }
}

/// Whether a call of a walk is its last (`Session::make_calls`), which only a payload of shared memory
/// is handed by.
#[cfg(feature = "transport-shm")]
pub(super) type LastOfWalk = bool;

/// What a build with no shared memory is told of a walk's last call: nothing, in no byte.
#[cfg(not(feature = "transport-shm"))]
pub(super) type LastOfWalk = core::marker::PhantomData<bool>;

/// The calls of a hand-out's room begun and not ended yet, the one being made first among them
/// (`Session::make_calls`). Dropped only where a panic unwinds out of a call, and then it ends them
/// all: a door that catches a panic of the engine's own leaves the session standing, and its close
/// waits for every call begun on its rows.
struct CallsLeft<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
{
    session: &'a Session<L, C, Abi>,
    calls: &'a mut PinnedSubscribers<CoopRows<Abi>>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    CallsLeft<'_, L, C, Abi>
{
    /// End the first call of the room by the one end every kind's call shares: `None` where it held
    /// none. A row undeclared while the call ran is let go of as its last call ends.
    #[inline(always)]
    fn end_first(&mut self) -> Option<Ended> {
        let call = self.calls.take()?;
        // SAFETY: the call was begun on its row by the pin and is ended once, as it leaves the
        // room, with no lock held.
        let end = unsafe { super::finish(call) };
        let again = matches!(end, CallEnd::Again);
        self.session.entity_call_ended(end);
        Some(if again { Ended::Again } else { Ended::Done })
    }
}

/// What the end of a room's call leaves its maker ([`CallsLeft::end_first`]).
#[derive(PartialEq, Eq)]
enum Ended {
    /// Nothing.
    Done,
    /// A walk for what the row was found owed while the call ran ([`CallEnd::Again`]).
    Again,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> Drop
    for CallsLeft<'_, L, C, Abi>
{
    #[cold]
    #[inline(never)]
    fn drop(&mut self) {
        while self.end_first().is_some() {}
    }
}

/// The call of a get's row while a hand-out makes it, where there is one: ended as this drops
/// where a panic unwinds out of the callback, as [`CallsLeft`] ends a room's, and taken back by its
/// maker otherwise ([`Self::made`]).
#[cfg(feature = "query")]
struct GetLeft<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> {
    session: &'a Session<L, C, Abi>,
    call: Option<GetCall<Abi>>,
}

#[cfg(feature = "query")]
impl<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    GetLeft<'a, L, C, Abi>
{
    #[inline(always)]
    fn new(session: &'a Session<L, C, Abi>, call: Option<GetCall<Abi>>) -> Self {
        Self { session, call }
    }

    /// The call, its callback returned, for its maker to end.
    #[inline(always)]
    fn made(mut self) -> Option<GetCall<Abi>> {
        self.call.take()
    }
}

#[cfg(feature = "query")]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> Drop
    for GetLeft<'_, L, C, Abi>
{
    #[inline(always)]
    fn drop(&mut self) {
        if let Some(call) = self.call.take() {
            self.session.get_call_ended(call.end());
        }
    }
}

/// The first pin of a hand-out (`Session::call_pinned`).
pub(super) enum FirstPin<
    'a,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    /// Left to the hand-out, under the hold its producer read the record under, which is let go of
    /// before the first call.
    Under(LiveCore<'a, L, C, Abi>),
    /// Made by the producer: whether it reached the table's end.
    Made(bool),
}

/// One walk of the one hand-out: what it hands each call it makes, and what it pins the rows of the
/// one table of entities after a full room by (`Session::pin_walk`). The record and the walk are
/// the caller's, borrowed for as long as the hand-out runs.
pub(super) enum Walk<#[cfg(wz_walks_records)] 'w, #[cfg(wz_walks_records)] 'r> {
    /// A sample, for the subscribers `fan` reaches.
    #[cfg(wz_hands_samples)]
    Sample(
        &'w SampleRef<'w>,
        &'w mut wz_session_core::session_tables::PinnedFanOut<'r>,
    ),
    /// A token's news, for the liveliness subscribers a fan reaches, or, with none, for the rows
    /// its pinner named alone (a routed token's); and whether it answers an Interest for the tokens
    /// that stand.
    #[cfg(feature = "liveliness")]
    Token(
        wz_session_core::declare::liveliness_sample::LivelinessSample<'w>,
        Option<&'w mut PinnedFanOut<'r>>,
        bool,
    ),
    /// A token the session has no row for, for the columns alone of the liveliness subscribers a
    /// fan reaches.
    #[cfg(all(feature = "liveliness", feature = "advanced"))]
    TokenMissed(
        wz_session_core::declare::liveliness_sample::LivelinessSample<'w>,
        &'w mut PinnedFanOut<'r>,
    ),
    /// The history a liveliness subscriber's declaration is owed, a token a pin: each pin takes the
    /// next token the session knows into the walk and pins the subscriber's row alone.
    #[cfg(feature = "liveliness")]
    History(&'w mut HistoryWalk),
    /// The verdict a matching listener is owed, for the one listener each pin finds owed one: the
    /// pin writes the verdict here as it begins the listener's call.
    Verdict(bool),
}

/// What a get's row is handed by the call it carries (`Session::call_get`).
#[cfg(feature = "query")]
pub(super) enum GetHand<'w, 'r, Abi: EngineCallbacks> {
    /// A reply the row admitted, for the call the admission began on it.
    Reply(&'w ReplyRef<'r>, GetCall<Abi>),
    /// A get an end of gets took out of the tables, handed what it held, then its timeout, where the
    /// taker has its callback in hand.
    Ended {
        taken: &'w mut TakenGet<Abi>,
        /// The nodes the session had come to reach as it was taken (`GetRoom::nodes_came`).
        #[cfg(feature = "advanced")]
        nodes: u32,
    },
}

/// Give back what `news` holds of the key arena of the session `held` is of, the news handed: before a
/// next token is written in it, and once none is.
#[cfg(feature = "liveliness")]
#[inline]
fn let_go_news<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    held: &LiveCore<'_, L, C, Abi>,
    news: &mut TokenNews,
) {
    if let Some(long) = news.take_long() {
        held.keys_locked().give_back(long);
    }
}

/// What a history's walk ([`Walk::History`]) carries from one pin to the next: the subscriber it
/// is owed to, and its walk of the tokens the session knows, which holds the token its last pin
/// took.
#[cfg(feature = "liveliness")]
pub(super) struct HistoryWalk {
    handle: LivelinessSubscriberHandle,
    walk: registry::KnownWalk,
    /// The keys a session told of keys owes its subscriber, those not handed yet.
    #[cfg(feature = "liveliness-by-key")]
    known: Option<KnownKeys>,
}

#[cfg(feature = "liveliness")]
impl HistoryWalk {
    /// The history owed to the subscriber `handle` names, before its first token.
    fn new(handle: LivelinessSubscriberHandle) -> Self {
        Self {
            handle,
            walk: registry::KnownWalk::new(),
            #[cfg(feature = "liveliness-by-key")]
            known: None,
        }
    }

    /// The token the last pin took, as its subscriber is told it.
    fn sample(&self) -> LivelinessSample<'_> {
        LivelinessSample {
            kind: LivelinessSampleKind::Put,
            keyexpr: self.walk.key(),
            token_id: self.walk.at().token_id(),
        }
    }
}

/// What a query's walk reads of the face the query came over, read with the query: the
/// generation it is answered under, and the node at the far end of that face's link.
#[cfg(feature = "queryable")]
#[derive(Clone, Copy)]
pub(super) struct QueryFrom {
    pub(super) generation: u64,
    /// Whether the query was refused for want of a row, so the queryables it reaches are not
    /// handed it.
    pub(super) refused: bool,
    #[cfg(feature = "link-peer")]
    pub(super) link_peer: Option<SessionZid>,
}
