// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session as its router's local face: the rows the router fills for the session it speaks
//! for, kept with the router whose answers they are. The router hands a subscriber it hosts for
//! the session a sample, a queryable it hosts a query, and tells the session the replies and ends
//! of its gets and the tokens of other nodes, all under its tables' guard; [`LocalFace`] keeps each
//! until the engine's own entry hands it out with neither the router's tables nor the session's
//! lock held. [`MatchAnswers`] keeps what the router last answered for the keys the session's
//! write filters count, which the filters read in the faces' stead once the router speaks for the
//! session. An engine that runs the router for its session holds one of each and drives them; the
//! hand-out itself, and what a hosted entity is to the session, are the engine's.

use std::collections::VecDeque;
use std::sync::Arc;

use wz_host_sync::atomic::{AtomicU32, AtomicU8, Ordering};
use wz_host_sync::{Mutex, MutexGuard};
use wz_session_core::query_sink::{QueryRef, ReplyError, ReplyOut};
use wz_session_core::reply::ReplyReceive;
use wz_session_core::sample::Sample;
use wz_session_core::session_tables::DeclaredRow;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::wire_id::RequestId;

use crate::router_forward::{LocalFaceEvent, MatchPlane};

pub use tokens::{HeardTokens, RoutedTokens, TokenSample};

/// Whose turn it is to hand out what a queue holds: one thread at a time, so what was queued in an
/// order is handed in it. A thread that finds another handing marks what it came for owed and
/// leaves it to that thread, which reads the mark as it ends and hands out again, so a callback
/// may come back here and nothing queued is left behind.
pub struct HandOut(AtomicU8);

/// No thread hands out.
const HANDING_NONE: u8 = 0;
/// A thread hands out.
const HANDING: u8 = 1;
/// A thread hands out, and another came since it last looked.
const HANDING_OWED: u8 = 2;

impl Default for HandOut {
    fn default() -> Self {
        Self(AtomicU8::new(HANDING_NONE))
    }
}

impl HandOut {
    /// Hand out by `all`, which empties the queue, on this thread or by the one that hands now.
    pub fn hand(&self, mut all: impl FnMut()) {
        if self.0.swap(HANDING_OWED, Ordering::AcqRel) != HANDING_NONE {
            return;
        }
        loop {
            // A swap, so the thread that marked what it came for owed is read before the look
            // below: what it queued is in the queue by then.
            self.0.swap(HANDING, Ordering::AcqRel);
            all();
            if self
                .0
                .compare_exchange(HANDING, HANDING_NONE, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return;
            }
        }
    }
}

/// What answers a query the router handed a hosted queryable: the last drop of it lets the router
/// send the query's Final.
pub trait AnswersRouted: Send + Sync {
    /// Write one reply into a responder built as the router's handler's was.
    fn reply(&self, answer: &mut dyn FnMut(&mut dyn ReplyOut));

    /// Hold the replies sent to the face that asked, where its session sends them with the Final
    /// ([`crate::face_io::FaceIo::hold_replies`]), and say whether this call raised the hold,
    /// which its caller ends with [`Self::end_with_replies`].
    fn hold_replies(&self) -> bool;

    /// Drop this, then end the hold [`Self::hold_replies`] raised: the Final a last drop sends
    /// leaves with the replies held.
    fn end_with_replies(self: Arc<Self>);
}

/// How a query the router handed a hosted queryable is answered.
pub type RoutedReply = Arc<dyn AnswersRouted>;

/// The session as the router's local face. `H` is what the engine hosts an entity of the session
/// as, kept by the row's word (`DeclaredRow::to_bits`) so the engine can let go of it by its row.
pub struct LocalFace<H> {
    /// Each sample the router handed a subscriber it hosts for the session, with that
    /// subscriber's row, oldest first.
    owed: Mutex<VecDeque<(DeclaredRow, Sample)>>,
    hosted: Mutex<Vec<(u64, H)>>,
    /// Each query the router handed a queryable it hosts for the session, oldest first.
    queries: Mutex<VecDeque<RoutedQuery>>,
    /// The queries handed to a queryable's callback that a callback runs on or the program keeps.
    answering: Mutex<Vec<RoutedAnswer>>,
    /// The request id the next query the router hands is answered under.
    next_rid: AtomicU32,
    /// What the router told the session of its gets and of the tokens of other nodes, oldest
    /// first.
    told: Mutex<VecDeque<LocalFaceEvent>>,
    /// What the session's liveliness subscribers and liveliness gets know of the tokens the router
    /// told it: empty in a build whose session keeps no tokens.
    tokens: Mutex<RoutedTokens>,
    /// Whose turn it is to hand the samples the tokens owe.
    handing_tokens: HandOut,
    /// The id the next interest the session asks the router for tokens under takes: one numbering
    /// for its liveliness subscribers and its liveliness gets, apart from the entities' ids.
    next_interest: std::sync::atomic::AtomicU64,
    /// How a reply the router routed to the session is read, as a face's are.
    replies: Mutex<ReplyReceive>,
}

impl<H> Default for LocalFace<H> {
    fn default() -> Self {
        Self {
            owed: Mutex::new(VecDeque::new()),
            hosted: Mutex::new(Vec::new()),
            queries: Mutex::new(VecDeque::new()),
            answering: Mutex::new(Vec::new()),
            next_rid: AtomicU32::new(0),
            told: Mutex::new(VecDeque::new()),
            tokens: Mutex::new(RoutedTokens::default()),
            handing_tokens: HandOut::default(),
            next_interest: std::sync::atomic::AtomicU64::new(0),
            replies: Mutex::new(ReplyReceive::default()),
        }
    }
}

/// What [`LocalFace::keep_answer`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerKeep {
    /// One hold and one keep more of the query.
    Kept,
    /// No query the router handed is answered under the id.
    NotAnswering,
    /// The query's holds or keeps are at their count's end: nothing was kept.
    CountFull,
}

/// What [`LocalFace::release_answer`] lets go of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerRelease {
    /// The hold of the callback that ran on the query.
    Hold,
    /// One keep of the program's, with its hold; nothing when the query has no keep left.
    Keep,
}

/// The end of the answer to a query the router handed, once nothing holds the query.
pub struct ReleasedAnswer {
    /// What answers it, whose drop lets the router send the query's Final.
    pub reply: RoutedReply,
    /// Whether every reply made to it went to its requester.
    pub whole: bool,
    /// Whether its requester is still to be told that the answer is not whole, before the Final.
    pub owes_err: bool,
}

impl<H> LocalFace<H> {
    /// Keep `sample`, which the router handed the subscriber of `row`.
    pub fn owe(&self, row: DeclaredRow, sample: Sample) {
        self.owed.lock().push_back((row, sample));
    }

    /// The oldest sample kept for a subscriber, taken.
    pub fn next_owed(&self) -> Option<(DeclaredRow, Sample)> {
        self.owed.lock().pop_front()
    }

    /// Host the row whose word is `word` as what `make` returns, `make` called under the hold of
    /// the hosted rows so no other host of the same row runs beside it. Whether it was hosted:
    /// `false`, and `make` not called, for a row hosted already.
    pub fn host(&self, word: u64, make: impl FnOnce() -> H) -> bool {
        let mut hosted = self.hosted.lock();
        if hosted.iter().any(|(at, _)| *at == word) {
            return false;
        }
        let made = make();
        hosted.push((word, made));
        true
    }

    /// Let go of the row whose word is `word`: what it was hosted as, `None` for a row not hosted.
    pub fn unhost(&self, word: u64) -> Option<H> {
        let mut hosted = self.hosted.lock();
        let at = hosted.iter().position(|(at, _)| *at == word)?;
        Some(hosted.swap_remove(at).1)
    }

    /// How many hosted rows `which` admits.
    pub fn hosted_where(&self, which: impl Fn(&H) -> bool) -> usize {
        self.hosted
            .lock()
            .iter()
            .filter(|(_, hosted)| which(hosted))
            .count()
    }

    /// The request id the next query the router hands is answered under.
    pub fn next_rid(&self) -> RequestId {
        self.next_rid.fetch_add(1, Ordering::Relaxed)
    }

    /// Keep `query`, which the router handed a queryable it hosts.
    pub fn hand_query(&self, query: RoutedQuery) {
        self.queries.lock().push_back(query);
    }

    /// The oldest query kept for a queryable, taken.
    pub fn next_query(&self) -> Option<RoutedQuery> {
        self.queries.lock().pop_front()
    }

    /// A query answered under `rid` through `reply` is handed to its queryable's callback, which
    /// holds it until it returns.
    pub fn begin_answer(&self, rid: RequestId, reply: RoutedReply) {
        self.answering.lock().push(RoutedAnswer {
            rid,
            reply,
            holds: 1,
            kept: 0,
            cut: false,
            given_up: false,
        });
    }

    /// One keep more of the query answered under `rid`, by the program, with a hold of its own.
    pub fn keep_answer(&self, rid: RequestId) -> AnswerKeep {
        let mut answering = self.answering.lock();
        let Some(answer) = answering.iter_mut().find(|answer| answer.rid == rid) else {
            return AnswerKeep::NotAnswering;
        };
        let (Some(holds), Some(kept)) = (answer.holds.checked_add(1), answer.kept.checked_add(1))
        else {
            return AnswerKeep::CountFull;
        };
        answer.holds = holds;
        answer.kept = kept;
        AnswerKeep::Kept
    }

    /// What answers the query answered under `rid`: [`ReplyError::NoQuery`] for a query neither a
    /// callback runs on nor the program keeps, and [`ReplyError::NoRoom`] for one whose answer is
    /// given up ([`Self::give_up_answer`]), which takes no other reply. Called outside the hold of the
    /// answers, as a reply is routed under the router's tables.
    pub fn answer_reply(&self, rid: RequestId) -> Result<RoutedReply, ReplyError> {
        let answering = self.answering.lock();
        match answering.iter().find(|answer| answer.rid == rid) {
            None => Err(ReplyError::NoQuery),
            Some(answer) if answer.given_up => Err(ReplyError::NoRoom),
            Some(answer) => Ok(Arc::clone(&answer.reply)),
        }
    }

    /// The query answered under `rid` was told an Err in the place of a reply of its queryable's: its
    /// answer is not whole, and it takes others.
    pub fn answer_cut(&self, rid: RequestId) {
        let mut answering = self.answering.lock();
        if let Some(answer) = answering.iter_mut().find(|answer| answer.rid == rid) {
            answer.cut = true;
        }
    }

    /// The program gives up the answer to the query answered under `rid`: it takes no other reply, and
    /// the last let go of its holds is told whether an Err is owed before the Final
    /// ([`ReleasedAnswer::owes_err`]).
    pub fn give_up_answer(&self, rid: RequestId) {
        let mut answering = self.answering.lock();
        if let Some(answer) = answering.iter_mut().find(|answer| answer.rid == rid) {
            answer.given_up = true;
        }
    }

    /// Whether the query answered under `rid` is held still, by its callback or a keep: read with
    /// no hold taken of what answers it, whose last let go sends the query's Final.
    pub fn answers(&self, rid: RequestId) -> bool {
        self.answering.lock().iter().any(|answer| answer.rid == rid)
    }

    /// Let go of what `release` names of the query answered under `rid`. The last let go of
    /// returns the end of its answer, for the caller to drop outside the hold of the answers, which lets
    /// the router send the query's Final; `None` while anything holds it, for a keep given back
    /// twice, and for a query not answered.
    pub fn release_answer(&self, rid: RequestId, release: AnswerRelease) -> Option<ReleasedAnswer> {
        let mut answering = self.answering.lock();
        let at = answering.iter().position(|answer| answer.rid == rid)?;
        let answer = answering.get_mut(at)?;
        match release {
            AnswerRelease::Hold => {}
            AnswerRelease::Keep if answer.kept > 0 => answer.kept -= 1,
            AnswerRelease::Keep => return None,
        }
        answer.holds = answer.holds.saturating_sub(1);
        if answer.holds != 0 {
            return None;
        }
        let gone = answering.swap_remove(at);
        Some(ReleasedAnswer {
            whole: !gone.cut && !gone.given_up,
            owes_err: gone.given_up && !gone.cut,
            reply: gone.reply,
        })
    }

    /// Let go of every query kept and answered, each hold of the router's dropped outside the
    /// holds of the face: what an engine does as it lets go of the router, since the router keeps
    /// the handlers that keep the face.
    pub fn let_go_of_queries(&self) {
        let queries = core::mem::take(&mut *self.queries.lock());
        let answering = core::mem::take(&mut *self.answering.lock());
        drop((queries, answering));
    }

    /// Keep `event`, which the router told the session.
    pub fn tell(&self, event: LocalFaceEvent) {
        self.told.lock().push_back(event);
    }

    /// The oldest of what the router told the session, taken.
    pub fn next_told(&self) -> Option<LocalFaceEvent> {
        self.told.lock().pop_front()
    }

    /// What the session's liveliness subscribers and liveliness gets know of the tokens the router
    /// told it.
    pub fn tokens(&self) -> MutexGuard<'_, RoutedTokens> {
        self.tokens.lock()
    }

    /// Hand each sample the tokens owe to `hand`, in the order it was judged, whichever threads
    /// judged them, with nothing of the face held while `hand` runs.
    pub fn hand_token_samples(&self, mut hand: impl FnMut(TokenSample)) {
        self.handing_tokens.hand(|| loop {
            let owed = self.tokens.lock().next_owed();
            let Some(sample) = owed else {
                return;
            };
            hand(sample);
        });
    }

    /// The next interest the session asks the router for tokens under is numbered after `last`, the
    /// number of one the session asked its faces itself.
    pub fn interests_after(&self, last: u64) {
        self.next_interest.fetch_max(last, Ordering::Relaxed);
    }

    /// The id of an interest the session asks the router for tokens under: never zero.
    pub fn interest(&self) -> u64 {
        self.next_interest
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1)
    }

    /// How a reply the router routed to the session is read.
    pub fn replies(&self) -> MutexGuard<'_, ReplyReceive> {
        self.replies.lock()
    }
}

/// Where a query the router handed goes, and where it came from.
#[derive(Clone, Copy)]
pub struct RoutedTo {
    /// The row of the queryable the router handed it to.
    pub row: DeclaredRow,
    /// The link it came over, by the engine's number of it; `None` for a query of none of the
    /// session's links.
    #[cfg(feature = "link-history-gate")]
    pub link: Option<u64>,
}

/// A query the router handed a queryable it hosts for the session, copied out of the router's
/// call for the engine's own entry to hand to the queryable's row.
pub struct RoutedQuery {
    to: RoutedTo,
    rid: RequestId,
    keyexpr: String,
    parameters: Option<Vec<u8>>,
    /// The value: the buffer the router lent where it went through shared memory, which the
    /// queryable is handed as such (`QueryRef::payload_shared`), and a copy of the bytes the
    /// query carried otherwise.
    payload: Option<wz_session_core::link::RxBytes>,
    /// Whether `payload` is the buffer the router lent.
    payload_lent: bool,
    encoding: Option<(u32, Option<Vec<u8>>)>,
    attachment: Option<Vec<u8>>,
    source_info: Option<wz_session_core::sample::SourceInfo>,
    qos: wz_session_core::sample::QosLevel,
    requester: Option<[u8; 16]>,
    /// The node at the far end of the link it came over; `None` for a query of none of the
    /// session's links, and in a build whose queries name none.
    link_peer: Option<SessionZid>,
    reply: RoutedReply,
}

impl RoutedQuery {
    /// `query`, as the router handed it to the queryable `to` names, answered under `rid` through
    /// `reply`.
    pub fn of(to: RoutedTo, rid: RequestId, query: &QueryRef<'_>, reply: RoutedReply) -> Self {
        // Kept as the router lent it, a reference of its own, so the queryable reads the buffer
        // and not a copy, as a link's query in shared memory is handed.
        let (payload, payload_lent) = match query.payload_shared {
            Some(lent) => (Some(lent.clone()), true),
            None => (
                query
                    .payload
                    .map(|bytes| wz_session_core::link::RxBytes::from(bytes.to_vec())),
                false,
            ),
        };
        Self {
            to,
            rid,
            keyexpr: query.keyexpr.to_owned(),
            parameters: query.parameters.map(<[u8]>::to_vec),
            payload,
            payload_lent,
            encoding: query
                .encoding
                .map(|(id, schema)| (id, schema.map(<[u8]>::to_vec))),
            attachment: query.attachment.map(<[u8]>::to_vec),
            source_info: query
                .source_info
                .map(wz_session_core::sample::SourceRef::to_info),
            qos: query.qos,
            requester: query.requester,
            link_peer: query.stated_link_peer(),
            reply,
        }
    }

    /// The queryable the router handed it to, and the link it came over.
    pub fn to(&self) -> RoutedTo {
        self.to
    }

    /// The request id it is answered under.
    pub fn rid(&self) -> RequestId {
        self.rid
    }

    /// What answers it.
    pub fn reply(&self) -> &RoutedReply {
        &self.reply
    }

    /// The query as the queryable is shown it.
    pub fn record(&self) -> QueryRef<'_> {
        QueryRef {
            parameters: self.parameters.as_deref(),
            payload: self
                .payload
                .as_ref()
                .map(wz_session_core::link::RxBytes::as_slice),
            payload_shared: self.payload.as_ref().filter(|_| self.payload_lent),
            encoding: self
                .encoding
                .as_ref()
                .map(|(id, schema)| (*id, schema.as_deref())),
            attachment: self.attachment.as_deref(),
            source_info: self
                .source_info
                .as_ref()
                .map(wz_session_core::sample::SourceInfo::view),
            requester: self.requester,
            ..QueryRef::new(self.rid, &self.keyexpr, self.qos)
        }
        .stating_link_peer(self.link_peer)
    }
}

/// A query the router handed that a queryable's callback runs on or the program keeps: how many
/// of the two hold it, and how many of those are keeps. The last let go of drops the router's
/// hold, which sends the query's Final.
struct RoutedAnswer {
    rid: RequestId,
    reply: RoutedReply,
    holds: u32,
    kept: u32,
    /// Whether its requester was told an Err in the place of a reply.
    cut: bool,
    /// Whether the program gave its answer up.
    given_up: bool,
}

/// One answer of the router's that [`MatchAnswers`] keeps.
#[derive(Clone, PartialEq)]
pub struct MatchAnswer {
    pub plane: MatchPlane,
    pub key: String,
    /// The one node it was asked of (`FaceRouter::matching_to`), `None` for the other nodes
    /// together (`FaceRouter::matching`).
    pub node: Option<SessionZid>,
    /// Whether the router declared a match.
    pub declared: bool,
}

/// What the router last answered for each key the session's write filters count, as the engine
/// asked it outside every lock of the session.
pub struct MatchAnswers(Mutex<Vec<MatchAnswer>>);

impl Default for MatchAnswers {
    fn default() -> Self {
        Self(Mutex::new(Vec::new()))
    }
}

impl MatchAnswers {
    /// The router's answer for `plane` on `key`, asked of the one node `node` names or of the
    /// other nodes together: `None` for a question not asked yet.
    pub fn answered(&self, plane: MatchPlane, key: &str, node: Option<&[u8]>) -> Option<bool> {
        self.0
            .lock()
            .iter()
            .find(|answer| {
                answer.plane == plane
                    && answer.key == key
                    && answer.node.as_ref().map(SessionZid::as_slice) == node
            })
            .map(|answer| answer.declared)
    }

    /// Keep `answers` in place of the last: whether any answer moved.
    pub fn keep(&self, answers: Vec<MatchAnswer>) -> bool {
        let mut held = self.0.lock();
        let moved = *held != answers;
        *held = answers;
        moved
    }
}

mod tokens {
    use std::collections::{HashMap, HashSet, VecDeque};

    use wz_session_core::declare::liveliness_sample::LivelinessSampleKind;
    use wz_session_core::session_tables::{DeclaredRow, PendingGetHandle};

    /// A sample owed a liveliness subscriber's row: its kind, its key and the id it is told under.
    pub type TokenSample = (DeclaredRow, LivelinessSampleKind, String, u64);

    /// Each key a liveliness subscriber was told alive before the router was made, by the id it
    /// was told it under: the router's first token on such a key is counted and not told again.
    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct HeardTokens(HashMap<String, u64>);

    impl HeardTokens {
        /// The subscriber was told `key` alive under `token`; the first id it was told a key
        /// under is the one kept.
        pub fn hear(&mut self, key: &str, token: u64) {
            self.0.entry(key.to_owned()).or_insert(token);
        }

        fn take(&mut self, key: &str) -> Option<u64> {
            self.0.remove(key)
        }
    }

    /// A token a subscriber counts on a key, by who numbers it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    enum TokenOf {
        /// Another node's, by the id the router tells it under.
        Routed(u64),
        /// The session's own, by its entity id.
        Own(u64),
    }

    /// What the session knows of the tokens alive, the other nodes' as the router told it
    /// (`LocalFaceEvent::TokenUp` and `LocalFaceEvent::TokenDown`) and its own, where the ABI
    /// tells a session its own (`RoutedTokens::own_up`), for its liveliness subscribers and
    /// liveliness gets: a subscriber is told a key when the first token it counts on it comes alive
    /// and when the last goes, under the id it was told the key under, as a session's table of
    /// remote tokens tells it. Both are counted here, under the one hold of the face, and what
    /// they owe is queued as it is judged: a judge of each apart, reading the other's count,
    /// misses the key both bring at once and tells the end both make twice.
    #[derive(Default)]
    pub struct RoutedTokens {
        /// The key of each token of the session's own, by its entity id.
        own: HashMap<u64, String>,
        /// The samples judged and not handed yet, in the order they were judged.
        owed: VecDeque<TokenSample>,
        /// The key of each token the router told, by the id it numbers it: the key a retraction by
        /// id is about.
        remote: HashMap<u64, String>,
        subscribers: Vec<RoutedLiveliness>,
        /// The liveliness gets a router above this one has not ended, by the interest they asked
        /// under.
        gets: Vec<RoutedTokensGet>,
    }

    /// A liveliness subscriber of the session, as the router's tokens reach it.
    struct RoutedLiveliness {
        /// The interest it asked the router under.
        interest: u64,
        row: DeclaredRow,
        pattern: String,
        history: bool,
        /// Each key it counts alive: the id it was told the key under, and the tokens it counts
        /// on it.
        alive: HashMap<String, (u64, HashSet<TokenOf>)>,
        heard: HeardTokens,
    }

    /// A liveliness get of the session the router asks a router above it for: the keys it was
    /// handed.
    struct RoutedTokensGet {
        interest: u64,
        get: PendingGetHandle,
        told: Vec<String>,
    }

    impl RoutedLiveliness {
        /// `token` is alive on `key`, which the subscriber meets: counted, and told when it is
        /// the first the subscriber counts on the key and `tell` is set.
        fn learn(
            &mut self,
            token: TokenOf,
            key: &str,
            tell: bool,
            owed: &mut VecDeque<TokenSample>,
        ) {
            let (TokenOf::Routed(id) | TokenOf::Own(id)) = token;
            let heard = self.heard.take(key);
            let held = self
                .alive
                .entry(key.to_owned())
                .or_insert_with(|| (heard.unwrap_or(id), HashSet::new()));
            let first = held.1.is_empty();
            if held.1.insert(token) && first && tell && heard.is_none() {
                owed.push_back((self.row, LivelinessSampleKind::Put, key.to_owned(), held.0));
            }
        }

        /// `gone` are no longer alive on `key`: told the key is gone when it counts no token on
        /// it any more, under the id it was told it under, and under `fallback` when it was never
        /// told it, as upstream's retraction of a token a session was never told reaches it.
        fn forget(
            &mut self,
            gone: &[TokenOf],
            key: &str,
            fallback: u64,
            owed: &mut VecDeque<TokenSample>,
        ) {
            let told = match self.alive.get_mut(key) {
                Some(held) => {
                    for token in gone {
                        held.1.remove(token);
                    }
                    if !held.1.is_empty() {
                        return;
                    }
                    let told = held.0;
                    self.alive.remove(key);
                    told
                }
                None => self.heard.take(key).unwrap_or(fallback),
            };
            owed.push_back((self.row, LivelinessSampleKind::Delete, key.to_owned(), told));
        }
    }

    impl RoutedTokens {
        /// A liveliness subscriber of `row` on `pattern` asks the router under `interest`, told
        /// the tokens alive as it asks when `history`, but for the keys `heard` names. The
        /// session's own tokens alive now are counted and not told: they stood before it, and its
        /// history of them is the session's to hand. The interest it asks under: that of the first
        /// call for a row that stands here already, which changes nothing.
        pub fn subscribe(
            &mut self,
            interest: u64,
            row: DeclaredRow,
            pattern: &str,
            history: bool,
            heard: HeardTokens,
        ) -> u64 {
            if let Some(stands) = self.subscribers.iter().find(|sub| sub.row == row) {
                return stands.interest;
            }
            let mut sub = RoutedLiveliness {
                interest,
                row,
                pattern: pattern.to_owned(),
                history,
                alive: HashMap::new(),
                heard,
            };
            for (id, key) in &self.own {
                if wz_session_core::keyexpr_match::keyexpr_intersects(pattern, key) {
                    sub.learn(TokenOf::Own(*id), key, false, &mut self.owed);
                }
            }
            self.subscribers.push(sub);
            interest
        }

        /// The subscriber of `row` is gone.
        pub fn unsubscribe(&mut self, row: DeclaredRow) {
            self.subscribers.retain(|sub| sub.row != row);
        }

        /// The session's own token `id` is alive on `key`. Nothing for one counted already.
        pub fn own_up(&mut self, id: u64, key: &str) {
            if self.own.contains_key(&id) {
                return;
            }
            self.own.insert(id, key.to_owned());
            for sub in &mut self.subscribers {
                if wz_session_core::keyexpr_match::keyexpr_intersects(&sub.pattern, key) {
                    sub.learn(TokenOf::Own(id), key, true, &mut self.owed);
                }
            }
        }

        /// The session's own token `id` is gone. Nothing for one not counted.
        pub fn own_down(&mut self, id: u64) {
            let Some(key) = self.own.remove(&id) else {
                return;
            };
            for sub in &mut self.subscribers {
                if wz_session_core::keyexpr_match::keyexpr_intersects(&sub.pattern, &key) {
                    sub.forget(&[TokenOf::Own(id)], &key, id, &mut self.owed);
                }
            }
        }

        /// The oldest sample judged and not handed yet, taken.
        pub fn next_owed(&mut self) -> Option<TokenSample> {
            self.owed.pop_front()
        }

        /// The router told token `id` alive on `key`: pushed to every subscriber that meets the
        /// key, or, as the answer to the interest `interest`, to that subscriber alone, told only
        /// if it asked for history. The first announcement of an id wins.
        pub fn up(&mut self, id: u64, key: String, interest: Option<u64>) {
            if *self.remote.entry(id).or_insert_with(|| key.clone()) != key {
                return;
            }
            for sub in &mut self.subscribers {
                if !wz_session_core::keyexpr_match::keyexpr_intersects(&sub.pattern, &key) {
                    continue;
                }
                match interest {
                    None => sub.learn(TokenOf::Routed(id), &key, true, &mut self.owed),
                    Some(asked) if asked == sub.interest => {
                        let history = sub.history;
                        sub.learn(TokenOf::Routed(id), &key, history, &mut self.owed);
                    }
                    Some(_) => {}
                }
            }
        }

        /// The router told token `id` gone, or, naming `key` and no id it numbered, every token
        /// of the other nodes on that key.
        pub fn down(&mut self, id: u64, key: Option<String>) {
            let (gone, key) = match (self.remote.remove(&id), key) {
                (Some(held), _) => (vec![id], held),
                (None, Some(key)) => {
                    let gone: Vec<u64> = self
                        .remote
                        .iter()
                        .filter(|(_, held)| **held == key)
                        .map(|(id, _)| *id)
                        .collect();
                    for id in &gone {
                        self.remote.remove(id);
                    }
                    (gone, key)
                }
                (None, None) => return,
            };
            let gone: Vec<TokenOf> = gone.into_iter().map(TokenOf::Routed).collect();
            for sub in &mut self.subscribers {
                if wz_session_core::keyexpr_match::keyexpr_intersects(&sub.pattern, &key) {
                    sub.forget(&gone, &key, id, &mut self.owed);
                }
            }
        }

        /// The liveliness get `get` asked a router above under `interest`, handed `told`
        /// already.
        pub fn ask(&mut self, interest: u64, get: PendingGetHandle, told: Vec<String>) {
            self.gets.push(RoutedTokensGet {
                interest,
                get,
                told,
            });
        }

        /// The router answered the get that asked under `interest` with a token on `key`: that
        /// get, and whether the key is new to it (then counted as told); `None` for an interest
        /// no get asked under.
        pub fn answer_get(&mut self, interest: u64, key: &str) -> Option<(PendingGetHandle, bool)> {
            let get = self.gets.iter_mut().find(|get| get.interest == interest)?;
            let new = !get.told.iter().any(|told| told == key);
            if new {
                get.told.push(key.to_owned());
            }
            Some((get.get, new))
        }

        /// The get that asked under `interest` is answered whole: taken, `None` for an interest
        /// no get asked under.
        pub fn end_get(&mut self, interest: u64) -> Option<PendingGetHandle> {
            let at = self.gets.iter().position(|get| get.interest == interest)?;
            Some(self.gets.swap_remove(at).get)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use wz_session_core::session_tables::DeclaredTable;

        fn row() -> DeclaredRow {
            DeclaredRow {
                table: DeclaredTable::LivelinessSubscribers,
                row: core::num::NonZeroU32::MIN,
            }
        }

        fn subscriber(history: bool, heard: &[(&str, u64)]) -> RoutedLiveliness {
            let mut known = HeardTokens::default();
            for (key, id) in heard {
                known.hear(key, *id);
            }
            RoutedLiveliness {
                interest: 1,
                row: row(),
                pattern: "demo/**".to_owned(),
                history,
                alive: HashMap::new(),
                heard: known,
            }
        }

        fn told(owed: &mut VecDeque<TokenSample>) -> Vec<(bool, String, u64)> {
            owed.drain(..)
                .map(|(_, kind, key, id)| (kind == LivelinessSampleKind::Put, key, id))
                .collect()
        }

        fn put(key: &str, id: u64) -> (bool, String, u64) {
            (true, key.to_owned(), id)
        }

        fn delete(key: &str, id: u64) -> (bool, String, u64) {
            (false, key.to_owned(), id)
        }

        fn get(bits: u32) -> PendingGetHandle {
            core::num::NonZeroU32::new(bits)
                .and_then(PendingGetHandle::from_bits)
                .expect("a handle of nonzero bits")
        }

        /// A key a subscriber was told before the router was made is not told again when the
        /// router answers its history, and its retraction is told under the id it was told it
        /// under; a key it was not told is. Turned red by a count that does not read
        /// `RoutedLiveliness::heard` (the heard key told twice, its retraction under the
        /// router's id).
        #[test]
        fn a_key_heard_before_the_router_is_not_told_again() {
            let mut sub = subscriber(true, &[("demo/a", 7)]);
            let mut owed = VecDeque::new();
            sub.learn(TokenOf::Routed(40), "demo/a", true, &mut owed);
            sub.learn(TokenOf::Routed(41), "demo/b", true, &mut owed);
            assert_eq!(
                told(&mut owed),
                [put("demo/b", 41)],
                "the heard key is counted, not told"
            );
            sub.forget(&[TokenOf::Routed(40)], "demo/a", 40, &mut owed);
            assert_eq!(
                told(&mut owed),
                [delete("demo/a", 7)],
                "gone under the id it was told"
            );
        }

        /// The control: with nothing heard before, the router's history is told, and a key a
        /// subscriber with no history counts is not told until a token on it comes alive after.
        #[test]
        fn a_key_heard_of_no_face_is_told_as_the_router_tells_it() {
            let mut sub = subscriber(true, &[]);
            let mut owed = VecDeque::new();
            sub.learn(TokenOf::Routed(40), "demo/a", true, &mut owed);
            assert_eq!(told(&mut owed), [put("demo/a", 40)]);
            let mut quiet = subscriber(false, &[]);
            quiet.learn(TokenOf::Routed(40), "demo/a", false, &mut owed);
            assert!(
                owed.is_empty(),
                "a history it did not ask for is counted alone"
            );
            quiet.forget(&[TokenOf::Routed(40)], "demo/a", 40, &mut owed);
            assert_eq!(told(&mut owed), [delete("demo/a", 40)]);
        }

        /// The first id a key is heard under is the one kept. Turned red by `HeardTokens::hear`
        /// writing over the id it holds.
        #[test]
        fn heard_tokens_keep_the_first_id_of_a_key() {
            let mut heard = HeardTokens::default();
            heard.hear("demo/a", 7);
            heard.hear("demo/a", 9);
            assert_eq!(heard.take("demo/a"), Some(7));
            assert_eq!(heard.take("demo/a"), None, "taken once");
        }

        /// A subscriber is told the tokens the router pushes on keys it meets, and nothing once it
        /// is gone; a token on a key it does not meet is not told. Turned red by
        /// `RoutedTokens::unsubscribe` keeping the subscriber, or `RoutedTokens::up` telling a
        /// subscriber whose pattern the key does not meet.
        #[test]
        fn a_subscriber_is_told_its_keys_until_it_unsubscribes() {
            let mut tokens = RoutedTokens::default();
            tokens.subscribe(3, row(), "demo/**", false, HeardTokens::default());
            tokens.up(40, "demo/a".to_owned(), None);
            tokens.up(41, "other/a".to_owned(), None);
            assert_eq!(told(&mut tokens.owed), [put("demo/a", 40)]);
            tokens.down(40, None);
            assert_eq!(told(&mut tokens.owed), [delete("demo/a", 40)]);
            tokens.unsubscribe(row());
            tokens.up(42, "demo/b".to_owned(), None);
            assert!(tokens.owed.is_empty(), "a subscriber gone is told nothing");
        }

        /// A row asks under one interest however often it is said to stand, and keeps what it
        /// counts. Turned red by a second `RoutedTokens::subscribe` of a row made a subscriber of
        /// its own, which is told each key twice.
        #[test]
        fn a_row_subscribes_once() {
            let mut tokens = RoutedTokens::default();
            let asked = |tokens: &mut RoutedTokens, interest| {
                tokens.subscribe(interest, row(), "demo/**", false, HeardTokens::default())
            };
            assert_eq!(asked(&mut tokens, 3), 3);
            tokens.up(40, "demo/a".to_owned(), None);
            assert_eq!(asked(&mut tokens, 4), 3);
            tokens.up(41, "demo/a".to_owned(), None);
            assert_eq!(told(&mut tokens.owed), [put("demo/a", 40)]);
        }

        /// A key the session and another node hold is told once and ends once, whichever comes
        /// and goes first, both changes made before anything is handed out: two that come tell
        /// one Put, two that go one Delete, and one that comes as the other goes tells nothing.
        /// Turned red by an own token counted apart from the routed ones, whose judge reads the
        /// other's count (no Put, two Deletes, a second Put).
        #[test]
        fn a_key_the_session_and_another_node_hold_is_judged_once() {
            let own = |tokens: &mut RoutedTokens, alive: bool| match alive {
                true => tokens.own_up(5, "demo/a"),
                false => tokens.own_down(5),
            };
            let routed = |tokens: &mut RoutedTokens, alive: bool| match alive {
                true => tokens.up(40, "demo/a".to_owned(), None),
                false => tokens.down(40, None),
            };
            type Change<'a> = &'a dyn Fn(&mut RoutedTokens, bool);
            for (first, second, id) in [
                (&own as Change<'_>, &routed as Change<'_>, 5),
                (&routed, &own, 40),
            ] {
                let mut tokens = RoutedTokens::default();
                tokens.subscribe(3, row(), "demo/**", false, HeardTokens::default());
                first(&mut tokens, true);
                second(&mut tokens, true);
                assert_eq!(told(&mut tokens.owed), [put("demo/a", id)], "two that come");
                first(&mut tokens, false);
                second(&mut tokens, false);
                assert_eq!(
                    told(&mut tokens.owed),
                    [delete("demo/a", id)],
                    "two that go"
                );
                first(&mut tokens, true);
                assert_eq!(told(&mut tokens.owed), [put("demo/a", id)]);
                second(&mut tokens, true);
                first(&mut tokens, false);
                assert!(tokens.owed.is_empty(), "held by the other throughout");
            }
        }

        /// A token of the session's own that stood as a subscriber asks is counted and not told,
        /// so another node's on its key is no news; one counted already is not counted again, and
        /// one never counted ends nothing. Turned red by `RoutedTokens::subscribe` passing over
        /// `own`, or telling what it counts there.
        #[test]
        fn the_sessions_own_tokens_stand_before_a_subscriber_that_asks_after_them() {
            let mut tokens = RoutedTokens::default();
            tokens.own_up(5, "demo/a");
            tokens.own_up(5, "demo/a");
            tokens.subscribe(3, row(), "demo/**", false, HeardTokens::default());
            tokens.up(40, "demo/a".to_owned(), None);
            tokens.own_down(6);
            assert!(tokens.owed.is_empty(), "the key was alive before");
            tokens.own_down(5);
            tokens.down(40, None);
            assert_eq!(told(&mut tokens.owed), [delete("demo/a", 5)]);
        }

        /// A get is handed each key once, and ends once; an interest no get asked under answers
        /// nothing. Turned red by `RoutedTokens::answer_get` not counting a key it handed, or
        /// `RoutedTokens::end_get` keeping the get it ends.
        #[test]
        fn a_get_is_handed_each_key_once_and_ends_once() {
            let mut tokens = RoutedTokens::default();
            tokens.ask(5, get(9), vec!["demo/a".to_owned()]);
            assert_eq!(tokens.answer_get(5, "demo/a"), Some((get(9), false)));
            assert_eq!(tokens.answer_get(5, "demo/b"), Some((get(9), true)));
            assert_eq!(tokens.answer_get(5, "demo/b"), Some((get(9), false)));
            assert_eq!(tokens.answer_get(6, "demo/b"), None, "no get asked under 6");
            assert_eq!(tokens.end_get(5), Some(get(9)));
            assert_eq!(tokens.end_get(5), None, "ended once");
            assert_eq!(
                tokens.answer_get(5, "demo/c"),
                None,
                "an ended get is handed nothing"
            );
        }

        /// A second row, so a test can hold two subscribers apart.
        fn other_row() -> DeclaredRow {
            DeclaredRow {
                table: DeclaredTable::LivelinessSubscribers,
                row: core::num::NonZeroU32::MAX,
            }
        }

        fn told_to(owed: &mut VecDeque<TokenSample>, to: DeclaredRow) -> Vec<(bool, String, u64)> {
            let mut to_it: VecDeque<TokenSample> = owed
                .iter()
                .filter(|sample| sample.0 == to)
                .cloned()
                .collect();
            told(&mut to_it)
        }

        /// A retraction that names a key and no id the router numbered ends every token of the
        /// other nodes on that key and no other, and the session's own keeps the key alive. Turned
        /// red by `RoutedTokens::down` ending one of them, or the own one with them.
        #[test]
        fn a_retraction_by_key_ends_every_routed_token_on_it() {
            let mut tokens = RoutedTokens::default();
            tokens.subscribe(3, row(), "demo/**", false, HeardTokens::default());
            for (id, key) in [(40, "demo/a"), (41, "demo/a"), (42, "demo/b")] {
                tokens.up(id, key.to_owned(), None);
            }
            tokens.owed.clear();
            tokens.down(0, Some("demo/a".to_owned()));
            assert_eq!(told(&mut tokens.owed), [delete("demo/a", 40)]);
            tokens.down(41, None);
            assert!(tokens.owed.is_empty(), "an ended id ends nothing again");
            tokens.own_up(5, "demo/b");
            tokens.down(0, Some("demo/b".to_owned()));
            assert!(tokens.owed.is_empty(), "the session's own holds the key");
            tokens.own_down(5);
            assert_eq!(told(&mut tokens.owed), [delete("demo/b", 42)]);
        }

        /// A token told as the answer to one subscriber's interest is that subscriber's alone, told
        /// to it if it asked for history and counted if it did not; one more token on the key,
        /// pushed to all, is news only to the one that counted none. Turned red by
        /// `RoutedTokens::up` telling an answer to every subscriber, or to one that asked for no
        /// history.
        #[test]
        fn an_answer_reaches_the_subscriber_that_asked_alone() {
            for history in [true, false] {
                let mut tokens = RoutedTokens::default();
                tokens.subscribe(3, row(), "demo/**", history, HeardTokens::default());
                tokens.subscribe(4, other_row(), "demo/**", true, HeardTokens::default());
                tokens.up(40, "demo/a".to_owned(), Some(3));
                let asked: &[_] = if history { &[put("demo/a", 40)] } else { &[] };
                assert_eq!(told_to(&mut tokens.owed, row()), asked, "history {history}");
                assert!(told_to(&mut tokens.owed, other_row()).is_empty());
                tokens.owed.clear();
                tokens.up(41, "demo/a".to_owned(), None);
                assert!(told_to(&mut tokens.owed, row()).is_empty(), "no news to it");
                assert_eq!(told_to(&mut tokens.owed, other_row()), [put("demo/a", 41)]);
            }
        }

        /// A key alive when a subscriber asked is told gone, whether or not it asked to be told
        /// what was alive. Turned red by `RoutedTokens::up` not counting an answer that is not told.
        #[test]
        fn a_key_alive_as_a_subscriber_asked_is_told_gone_whatever_its_history() {
            for history in [true, false] {
                let mut tokens = RoutedTokens::default();
                tokens.subscribe(3, row(), "demo/**", history, HeardTokens::default());
                tokens.up(40, "demo/a".to_owned(), Some(3));
                tokens.up(41, "demo/a".to_owned(), Some(3));
                tokens.owed.clear();
                tokens.down(40, None);
                assert!(tokens.owed.is_empty(), "history {history}: one is left");
                tokens.down(41, None);
                assert_eq!(told(&mut tokens.owed), [delete("demo/a", 40)]);
            }
        }

        /// An id retracted while no subscriber stood names the next key it is announced on. Turned
        /// red by `RoutedTokens::down` keeping the id of a token no subscriber counted, whose
        /// second key is then refused.
        #[test]
        fn a_retracted_id_is_free_for_another_key() {
            let mut tokens = RoutedTokens::default();
            tokens.up(40, "demo/a".to_owned(), None);
            tokens.down(40, None);
            tokens.subscribe(3, row(), "demo/**", false, HeardTokens::default());
            tokens.up(40, "demo/b".to_owned(), None);
            assert_eq!(told(&mut tokens.owed), [put("demo/b", 40)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn finals(count: &Arc<AtomicUsize>) -> RoutedReply {
        struct Final(Arc<AtomicUsize>);
        impl Drop for Final {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
        impl AnswersRouted for Final {
            fn reply(&self, _: &mut dyn FnMut(&mut dyn ReplyOut)) {}
            fn hold_replies(&self) -> bool {
                false
            }
            fn end_with_replies(self: Arc<Self>) {}
        }
        Arc::new(Final(Arc::clone(count)))
    }

    /// A row is hosted once: a second host of it makes nothing, and unhosting it gives back what
    /// it was hosted as, once. Turned red by `LocalFace::host` not reading the rows it hosts, or
    /// `LocalFace::unhost` keeping the row.
    #[test]
    fn a_row_is_hosted_once_and_let_go_of_once() {
        let face = LocalFace::<u8>::default();
        assert!(face.host(11, || 1));
        assert!(!face.host(11, || unreachable!("a hosted row is not made again")));
        assert!(face.host(12, || 2));
        assert_eq!(face.hosted_where(|hosted| *hosted == 1), 1);
        assert_eq!(face.unhost(11), Some(1));
        assert_eq!(face.unhost(11), None, "let go of once");
        assert_eq!(face.hosted_where(|_| true), 1);
    }

    /// A query is held by its callback and by each keep: the Final waits for the last, a keep
    /// given back twice lets go of nothing more, and an id no query is answered under keeps
    /// nothing. Turned red by `LocalFace::release_answer` letting a keep go without one held, or
    /// returning the answer before its last hold.
    #[test]
    fn a_query_is_answered_until_its_last_hold_goes() {
        let face = LocalFace::<u8>::default();
        let count = Arc::new(AtomicUsize::new(0));
        face.begin_answer(4, finals(&count));
        assert_eq!(face.keep_answer(5), AnswerKeep::NotAnswering);
        assert_eq!(face.keep_answer(4), AnswerKeep::Kept);
        assert!(face.answer_reply(4).is_ok());
        assert!(
            face.release_answer(4, AnswerRelease::Hold).is_none(),
            "kept still"
        );
        assert!(
            face.release_answer(4, AnswerRelease::Keep).is_some(),
            "the last hold"
        );
        assert_eq!(
            count.load(Ordering::Relaxed),
            1,
            "the Final once the last hold goes"
        );
        assert_eq!(
            face.answer_reply(4).err(),
            Some(ReplyError::NoQuery),
            "answered no more"
        );
        face.begin_answer(6, finals(&count));
        assert!(
            face.release_answer(6, AnswerRelease::Keep).is_none(),
            "no keep to give back"
        );
        assert!(face.release_answer(6, AnswerRelease::Hold).is_some());
    }

    /// A query is answered while it is held, and reading so takes no hold of what answers it, which
    /// would put its Final off. The CONTROL is the Final the one let go sends. Turned red by
    /// `LocalFace::answers` reading no row, or one gone.
    #[test]
    fn a_query_is_answered_while_it_is_held() {
        let face = LocalFace::<u8>::default();
        let count = Arc::new(AtomicUsize::new(0));
        assert!(!face.answers(4));
        face.begin_answer(4, finals(&count));
        assert!(face.answers(4) && !face.answers(5));
        drop(face.release_answer(4, AnswerRelease::Hold));
        assert_eq!(count.load(Ordering::Relaxed), 1, "CONTROL: its Final");
        assert!(!face.answers(4));
    }

    /// The end of an answer says whether it is whole and whether an Err is owed: one given up owes it
    /// and takes no reply from there, one its requester was told an Err of takes others and owes none,
    /// given up later or not. The CONTROL is the answer neither befell. Turned red by a given-up answer
    /// that takes a reply (`LocalFace::answer_reply`), or an end that reads one of the two for the
    /// other (`LocalFace::release_answer`).
    #[test]
    fn the_end_of_an_answer_says_what_its_requester_is_owed() {
        let face = LocalFace::<u8>::default();
        let count = Arc::new(AtomicUsize::new(0));
        for (cut, given_up) in [(false, false), (false, true), (true, false), (true, true)] {
            face.begin_answer(4, finals(&count));
            if cut {
                face.answer_cut(4);
            }
            if given_up {
                face.give_up_answer(4);
            }
            let refused = face.answer_reply(4).err();
            assert_eq!(refused, given_up.then_some(ReplyError::NoRoom));
            let end = face.release_answer(4, AnswerRelease::Hold);
            let end = end.map(|end| (end.whole, end.owes_err));
            assert_eq!(
                end,
                Some((!cut && !given_up, given_up && !cut)),
                "cut {cut}, given up {given_up}"
            );
        }
    }

    /// A keep past its count's end is refused and keeps nothing. Turned red by
    /// `LocalFace::keep_answer` wrapping its counts.
    #[test]
    fn a_keep_past_its_count_is_refused() {
        let face = LocalFace::<u8>::default();
        let count = Arc::new(AtomicUsize::new(0));
        face.begin_answer(4, finals(&count));
        if let Some(answer) = face.answering.lock().first_mut() {
            answer.kept = u32::MAX;
        }
        assert_eq!(face.keep_answer(4), AnswerKeep::CountFull);
        assert_eq!(
            face.answering.lock().first().map(|answer| answer.holds),
            Some(1)
        );
    }

    /// Letting go of the queries drops every hold of the router's. Turned red by
    /// `LocalFace::let_go_of_queries` keeping the answers.
    #[test]
    fn letting_go_of_the_queries_sends_each_final() {
        let face = LocalFace::<u8>::default();
        let count = Arc::new(AtomicUsize::new(0));
        face.begin_answer(1, finals(&count));
        face.begin_answer(2, finals(&count));
        face.let_go_of_queries();
        assert_eq!(count.load(Ordering::Relaxed), 2);
    }

    /// An answer is read by its plane, its key and its node; a question not asked reads as none,
    /// and keeping the same answers again moves nothing. Turned red by `MatchAnswers::answered`
    /// not reading the node, or `MatchAnswers::keep` reading every keep as a move.
    #[test]
    fn match_answers_are_read_by_plane_key_and_node() {
        let answers = MatchAnswers::default();
        let node = SessionZid::new(&[1, 2]).ok();
        let kept = vec![
            MatchAnswer {
                plane: MatchPlane::Subscribers,
                key: "demo/a".to_owned(),
                node: None,
                declared: true,
            },
            MatchAnswer {
                plane: MatchPlane::Subscribers,
                key: "demo/a".to_owned(),
                node,
                declared: false,
            },
        ];
        assert!(answers.keep(kept.clone()));
        assert!(!answers.keep(kept), "the same answers move nothing");
        assert_eq!(
            answers.answered(MatchPlane::Subscribers, "demo/a", None),
            Some(true)
        );
        assert_eq!(
            answers.answered(MatchPlane::Subscribers, "demo/a", Some([1u8, 2].as_slice())),
            Some(false)
        );
        assert_eq!(
            answers.answered(
                MatchPlane::Queryables {
                    complete_required: false
                },
                "demo/a",
                None
            ),
            None,
            "a plane not asked"
        );
    }
}
