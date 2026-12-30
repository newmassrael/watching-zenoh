// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an open reads its session's config from: the config, which counts the endpoints the
//! session dials and listens on, and their texts where the ABI keeps them, each written once
//! into the row the open lent for it in the session's arena
//! (`wz_runtime_coop::faces::EndpointTexts`), before anything is dialled or bound.
//!
//! The config counts the texts and holds none ([`Counted`]), and the input's [`OpenEndpoints`]
//! are views of where the ABI keeps them, so no text is a value of the heap at the open. The one
//! body that writes the rows is the engine's, and the rows are the one place the session reads an
//! endpoint from once it is open.

use wz_capi_port::group::GroupJoin;
use wz_runtime_coop::faces::{EndpointTextRefused, EndpointTexts};
use wz_session_core::endpoint::{read_endpoint, EndpointView};
use wz_session_core::limit_binding::UnlentRows;
use wz_session_core::limits::SessionLimits;
use wz_session_core::locator_directory::{LocatorText, LOCATOR_TEXT_BYTES};
use wz_session_core::placed::{ValuePlace, ValueWritten};

use crate::arena::{ArenaLimit, ArenaRefused};
use crate::engine::{CoopConfig, EndpointRefusal, OpenError, Refusal};

/// Which of a session's endpoints a text is: one it dials, or one it listens on.
pub use wz_runtime_coop::faces::EndpointRole;

/// Whether a session that listens on `endpoint` binds a datagram port for it
/// (`wz_runtime_coop::ip_stack`): a `udp/` endpoint, and a `dtls/` one where the build carries
/// that link, whose port is a `udp/` port's over a socket that seals its peers' datagrams
/// (`wz_runtime_coop::dtls_link`), written as one or as a `tls/` endpoint whose transport is
/// `dtls`.
pub fn binds_datagram_port(endpoint: &str) -> bool {
    #[cfg(feature = "link-dtls")]
    if crate::tls::dtls::is_dtls(endpoint)
        || (endpoint.starts_with("tls/")
            && wz_runtime_coop::locator_text::dtls_address_of_tls(&read_endpoint(endpoint))
                .is_some())
    {
        return true;
    }
    endpoint.starts_with("udp/")
}

/// An endpoint of an open as its one reading left it: the text its row holds, a part of the text
/// the ABI keeps, or, where the row's text is no part of it, the endpoint as the ABI keeps it, of
/// which the row's text is made ([`Self::write`]). Made where the ABI first reads the endpoint
/// ([`Self::read`], [`Self::of`]), so what the open does of it afterwards, its judgement, its count
/// of the rows and the write of its row, cuts nothing again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowText<'a> {
    // The text and nothing beside it: an open keeps a view of each endpoint in its frame.
    text: &'a str,
    // The endpoint as its config writes it, by which the config states its link's settings and the
    // form its keys go in: the row's text may leave a part of it out.
    #[cfg(any(feature = "link-settings", feature = "key-wire-forms"))]
    stated: &'a str,
}

impl<'a> RowText<'a> {
    /// The row's text of `endpoint`, of which `view` is the reading
    /// (`wz_runtime_coop::locator_text::link_text`); `None` where the reading refuses its form.
    pub fn read(endpoint: &'a str, view: &EndpointView<'a>) -> Option<Self> {
        let read = wz_runtime_coop::locator_text::link_text(endpoint, view)?;
        Some(Self::kept(endpoint, read))
    }

    /// The row's text of `endpoint` whose form its reading refuses ([`Self::read`]): the whole of
    /// it, for the dial or the listen to refuse by name.
    pub fn unread(endpoint: &'a str) -> Self {
        Self {
            text: endpoint,
            #[cfg(any(feature = "link-settings", feature = "key-wire-forms"))]
            stated: endpoint,
        }
    }

    /// The row's text of `endpoint`, read here.
    pub fn of(endpoint: &'a str) -> Self {
        Self::read(endpoint, &read_endpoint(endpoint)).unwrap_or(Self::unread(endpoint))
    }

    /// The row's text of `endpoint` whose reading read `read` of it.
    fn kept(endpoint: &'a str, read: &'a str) -> Self {
        #[cfg(not(any(feature = "link-settings", feature = "key-wire-forms")))]
        const {
            assert!(size_of::<Self>() == size_of::<&str>())
        };
        let whole = Self::unread(endpoint);
        if whole.made() {
            whole
        } else {
            Self {
                text: read,
                #[cfg(any(feature = "link-settings", feature = "key-wire-forms"))]
                stated: whole.stated,
            }
        }
    }

    /// Whether the row's text is made of `text`, which is then the endpoint as it is written: a
    /// `tls/` or a `dtls/` endpoint that states a config, whose material is no part of its row.
    /// Told by the text itself: one whose row's text is a part of it was cut before its config or
    /// states none.
    fn made(&self) -> bool {
        #[cfg(any(feature = "tls-mbedtls", feature = "tls-rustls"))]
        let sealed = self.text.starts_with("tls/");
        #[cfg(not(any(feature = "tls-mbedtls", feature = "tls-rustls")))]
        let sealed = false;
        #[cfg(feature = "link-dtls")]
        let sealed = sealed || self.text.starts_with("dtls/");
        sealed && !wz_session_core::locator_grammar::endpoint_config(self.text).is_empty()
    }

    /// The endpoint as its reading reads it: its row's text, or, for one whose row's text
    /// is made, the endpoint as the ABI keeps it, its material's keys with it.
    pub fn written(&self) -> &'a str {
        self.text
    }

    /// Whether the text is one a row ([`LocatorText`]) holds.
    pub fn fits(&self) -> bool {
        if self.made() {
            make_text(self.text, &mut LocatorText::new())
        } else {
            self.text.len() <= LOCATOR_TEXT_BYTES
        }
    }

    /// Write the row's text into `row`, handed empty: what its link is kept by and its material
    /// found by with its row (`wz_platform::tls_material`); `false` for a text past a row's room.
    pub fn write(&self, row: &mut LocatorText) -> bool {
        if self.made() {
            make_text(self.text, row)
        } else {
            wz_session_core::bounded::push_text(row, self.text).is_ok()
        }
    }
}

/// A list of endpoints of which a config holds only how many there are and how many of them a
/// listen binds a datagram port for: the texts are where the ABI keeps them, which its [`OpenEndpoints`] name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counted {
    /// How many endpoints the list names.
    pub count: usize,
    /// How many of them a listen binds a datagram port for ([`binds_datagram_port`]).
    pub udp: usize,
}

impl Counted {
    /// The count of `texts`.
    pub fn of<'a>(texts: impl IntoIterator<Item = &'a str>) -> Self {
        Self::default().and(texts)
    }

    /// This count with `texts` counted after it: a list read in two parts.
    pub fn and<'a>(self, texts: impl IntoIterator<Item = &'a str>) -> Self {
        texts.into_iter().fold(self, |counted, endpoint| Self {
            count: counted.count.saturating_add(1),
            udp: counted
                .udp
                .saturating_add(usize::from(binds_datagram_port(endpoint))),
        })
    }
}

/// The texts of a session's endpoints where the ABI keeps them: the endpoints to dial, in the
/// order the session dials them, then those to listen on, and the groups it joins. A value of no
/// type of the ABI's, so the open writes the rows in one body for every ABI.
#[derive(Clone, Copy)]
pub struct OpenEndpoints<'a> {
    /// The endpoints to dial, as views of where the ABI keeps them.
    pub dial: &'a [RowText<'a>],
    /// The endpoints to listen on, as views of where the ABI keeps them.
    pub listen: &'a [RowText<'a>],
    /// The groups to join, in the order of their rows, each endpoint a view of where the ABI
    /// keeps it.
    pub groups: &'a [GroupJoin<&'a str>],
}

impl OpenEndpoints<'static> {
    /// A session that dials and listens on nothing, as one that joins a group only.
    pub const NONE: Self = Self {
        dial: &[],
        listen: &[],
        groups: &[],
    };
}

/// The batch an open's endpoint texts are judged by ([`OpenEndpoints::judge`]): the bytes each link
/// of the session is lent. A build whose links state no batch of their own (`link-settings`) judges
/// no text by it and keeps nothing here, so its judgement carries no word it does not read.
#[derive(Clone, Copy)]
pub struct TextBatch(#[cfg(feature = "link-settings")] u16);

impl TextBatch {
    /// The batch of `bytes`.
    #[inline(always)]
    pub fn of(bytes: u16) -> Self {
        #[cfg(not(feature = "link-settings"))]
        let _ = bytes;
        Self(
            #[cfg(feature = "link-settings")]
            bytes,
        )
    }
}

#[cfg(any(feature = "link-settings", feature = "key-wire-forms"))]
impl<'a> OpenEndpoints<'a> {
    /// Each endpoint as the config writes it, by where the config lists it: every one to dial, then
    /// every one to listen on, then every group.
    pub(crate) fn rows(
        &self,
    ) -> impl Iterator<Item = (crate::engine::EndpointAt, &'a str)> + Clone + 'a {
        use crate::engine::EndpointAt;
        let listed = |list: &'a [RowText<'a>], at: fn(usize) -> EndpointAt| {
            list.iter()
                .enumerate()
                .map(move |(row, endpoint)| (at(row), endpoint.stated))
        };
        let groups = self.groups.iter().enumerate();
        listed(self.dial, EndpointAt::Dial)
            .chain(listed(self.listen, EndpointAt::Listen))
            .chain(groups.map(|(row, join)| (EndpointAt::Group(row), join.endpoint)))
    }
}

impl OpenEndpoints<'_> {
    /// Judge every text, each to dial and then each to listen on, as its row will hold it: the
    /// first whose row would be longer than a row, or which states a value its reader refuses or a
    /// key no reader of a sealed link reads, by its role and its row of its role's list. A key no
    /// reader reads of another link's text, or of a group's, is told once, here
    /// (`wz_session_core::endpoint::EndpointView::admits_keys`). The open judges them as a stage of their own,
    /// before its session's image is taken and before the frame that takes it, so no reading of a
    /// text lies under the open's lend; the lend answers what was found where the rows are counted
    /// (`Self::admit`). `batch` is the session's, which a text's own is held to.
    // Out of line: the caller's frame holds what was found and nothing of the reading.
    #[inline(never)]
    pub fn judge(&self, batch: TextBatch) -> JudgedTexts {
        let mut first = None;
        let found = &mut first;
        // By value, so a batch the build keeps nothing of is no word of the closure.
        self.walk(&mut move |role, row, endpoint| {
            *found = text_refusal(endpoint, batch).map(|why| FirstRefused { role, row, why });
            found.is_none()
        });
        for join in self.groups {
            wz_session_core::group_locator::tell_unread_keys(join.endpoint, false);
        }
        JudgedTexts(first)
    }

    /// Admit every text before the open takes anything, against `rows`, the rows the plan counts
    /// for each role (dials, listens), and what judging them found (`judged`, [`Self::judge`]):
    /// the first refusal in the order the open writes the texts, a text refused before the first
    /// row past its role's rows and that row's text judged before the row is counted. What
    /// [`Self::write_into`] writes afterwards is refused nothing but memory an allocator had no
    /// room for.
    // Out of line: the caller holds the refusal it answers, and no other.
    #[inline(never)]
    pub(crate) fn admit(&self, rows: (usize, usize), judged: JudgedTexts) -> Result<(), OpenError> {
        // Where a text stands in the order the open writes them: every dial before any listen.
        let order = |role: EndpointRole, row: usize| (role == EndpointRole::Listen, row);
        let past = [
            (EndpointRole::Dial, self.dial.len(), rows.0),
            (EndpointRole::Listen, self.listen.len(), rows.1),
        ]
        .into_iter()
        .find(|(_, asked, room)| asked > room);
        match (judged.0, past) {
            (Some(text), Some((role, _, room)))
                if order(text.role, text.row) <= order(role, room) =>
            {
                Err(text.refusal())
            }
            (_, Some((role, asked, room))) => Err(past_the_rows(role, asked, room)),
            (Some(text), None) => Err(text.refusal()),
            (None, None) => Ok(()),
        }
    }

    /// Read each text the open admitted ([`Self::admit`]) and write it into `rows`, the rows the
    /// open lent, every one to dial and then every one to listen on. Refused nothing where the
    /// rows lie in the session's arena; where they are taken of the allocator at the first text
    /// of their role, refused as the memory that had none to give.
    pub(crate) fn write_into(
        &self,
        rows: &mut EndpointTexts<crate::StatePolicy>,
    ) -> Result<(), Unwritten> {
        let mut written = Ok(());
        self.walk(&mut |role, _, endpoint| {
            written = write_text(rows, role, endpoint);
            written.is_ok()
        });
        written
    }

    /// Hand `visit` each text, every one to dial and then every one to listen on, with its role
    /// and its row of its role's list, until `visit` answers that the walk ends there. The one
    /// walk of the two roles' lists that the open's judgement and its write each make: out of line
    /// and generic over nothing, the one body of every ABI and every engine the open is made over.
    #[inline(never)]
    fn walk(&self, visit: &mut dyn FnMut(EndpointRole, usize, RowText<'_>) -> bool) {
        let lists = [
            (EndpointRole::Dial, self.dial),
            (EndpointRole::Listen, self.listen),
        ];
        for (role, list) in lists {
            for (row, endpoint) in list.iter().copied().enumerate() {
                if !visit(role, row, endpoint) {
                    return;
                }
            }
        }
    }

    /// Hand `read` each text to listen on, in the list's order, read as [`Self::write_into`] writes
    /// it into its row: what the open reads of them before it takes the rows. Out of line and
    /// generic over nothing, as `walk` is.
    #[inline(never)]
    pub(crate) fn read_listens(&self, read: &mut dyn FnMut(&str)) {
        for endpoint in self.listen {
            // A text past a row's room has no row: the open refuses it when it admits the texts.
            if !endpoint.made() {
                if endpoint.fits() {
                    read(endpoint.text);
                }
                continue;
            }
            let mut row = LocatorText::new();
            if endpoint.write(&mut row) {
                read(&row);
            }
        }
    }
}

/// Why an admitted text is not written ([`OpenEndpoints::write_into`]): none where the rows lie in
/// the session's arena, whose plan counted them and which [`OpenEndpoints::admit`] admitted every
/// text against.
pub(crate) type Unwritten = core::convert::Infallible;

/// Why the open refuses `endpoint`: a sealed link's that states a key nothing reads, a text its
/// row would not hold ([`RowText::write`]) as longer than a row, or one that states a value its
/// reader refuses; `None` for a text its row holds.
fn text_refusal(endpoint: RowText<'_>, batch: TextBatch) -> Option<TextRefusal> {
    // Judged on the endpoint as the ABI keeps it: a made text has left its material's keys out.
    // Asked of one that states a part past its locator, as few do.
    let locator = wz_session_core::locator_grammar::endpoint_locator(endpoint.text);
    if locator.len() != endpoint.text.len()
        && !wz_runtime_coop::locator_text::admits_keys(endpoint.text)
    {
        return Some(TextRefusal::KeyUnread);
    }
    // A text that is a part of the endpoint is judged where the ABI keeps it, and a made one where
    // it is made.
    if endpoint.made() {
        return made_refusal(endpoint, batch);
    }
    if endpoint.text.len() > LOCATOR_TEXT_BYTES {
        return Some(TextRefusal::TooLong);
    }
    value_refusal(endpoint.text, batch)
}

/// [`text_refusal`] of a text its row holds made (`RowText::made`), made here to be judged.
// Out of line: few endpoints are made, and the row's room would stand in the frame that judges
// every other.
#[cold]
#[inline(never)]
fn made_refusal(endpoint: RowText<'_>, batch: TextBatch) -> Option<TextRefusal> {
    let mut row = LocatorText::new();
    if !endpoint.write(&mut row) {
        return Some(TextRefusal::TooLong);
    }
    value_refusal(row.as_str(), batch)
}

/// Whether `kept`, a text as its row holds it, states a value its reader refuses.
#[inline(always)]
fn value_refusal(kept: &str, batch: TextBatch) -> Option<TextRefusal> {
    // A batch the endpoint states past `batch`, the bytes each link of the session is lent, one
    // that is no batch, or a word its key does not take, is a value of the text its reader
    // refuses, here before any link reads it (`LinkSettings::read_endpoint_config`).
    #[cfg(feature = "link-settings")]
    if wz_session_core::link_settings::LinkSettings::admit_endpoint_config(kept, batch.0).is_err() {
        return Some(TextRefusal::ValueRefused);
    }
    #[cfg(not(feature = "link-settings"))]
    let _ = (kept, batch);
    None
}

/// What judging an open's endpoint texts found ([`OpenEndpoints::judge`]): the first text whose
/// row would not hold it, by its role, its row of its role's list and why, in a few bytes the open's
/// frames hold beside its input. Made only by that judgement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub struct JudgedTexts(Option<FirstRefused>);

/// The first text a judgement refused ([`JudgedTexts`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FirstRefused {
    role: EndpointRole,
    row: usize,
    why: TextRefusal,
}

/// Why a judged text's row would not hold it ([`text_refusal`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextRefusal {
    /// Its row's text is longer than a row.
    TooLong,
    /// It names a sealed link and states a key no reader reads.
    KeyUnread,
    /// It states a value its reader refuses (`link-settings`).
    #[cfg(feature = "link-settings")]
    ValueRefused,
}

impl FirstRefused {
    /// The open's refusal of the text, by its role and its row.
    fn refusal(self) -> OpenError {
        let why = match self.why {
            TextRefusal::TooLong => Refusal::TextTooLong,
            TextRefusal::KeyUnread => Refusal::KeyUnread,
            #[cfg(feature = "link-settings")]
            TextRefusal::ValueRefused => {
                Refusal::Locator(wz_session_core::transport_refusal::DialRefused::BadValue)
            }
        };
        refused(self.role, self.row, why)
    }
}

/// The open's refusal of `asked` texts of `role` past the `room` rows the plan counts for it.
fn past_the_rows(role: EndpointRole, asked: usize, room: usize) -> OpenError {
    let limit = match role {
        EndpointRole::Dial => ArenaLimit::MaxStaticConnect,
        EndpointRole::Listen => ArenaLimit::MaxAdminLocators,
    };
    let why = UnlentRows::OverCeiling {
        value: asked,
        ceiling: room,
    };
    OpenError::Arena(ArenaRefused::Limit { limit, why })
}

/// Write `endpoint`, an admitted text of `role`, into the next row of `role` in `rows` as its row
/// holds it ([`RowText::write`]).
fn write_text(
    rows: &mut EndpointTexts<crate::StatePolicy>,
    role: EndpointRole,
    endpoint: RowText<'_>,
) -> Result<(), Unwritten> {
    let written = rows.write_made(role, &mut |row| {
        if endpoint.write(row) {
            Ok(())
        } else {
            Err(EndpointTextRefused::TooLong {
                len: endpoint.text.len(),
            })
        }
    });
    match written {
        Ok(_) => Ok(()),
        // A text too long for a row, or one past the rows, which `admit` refused before the open
        // took them.
        Err(why) => {
            debug_assert!(false, "an admitted text is written: {why:?}");
            Ok(())
        }
    }
}

/// Write into `row`, handed empty, the text of `endpoint` its row holds ([`RowText::write`]), read
/// here; `false` for a text past a row's room.
pub fn row_text_into(endpoint: &str, row: &mut LocatorText) -> bool {
    RowText::of(endpoint).write(row)
}

/// Make in `row`, handed empty, the text of a `tls/` or a `dtls/` `endpoint` that states a config:
/// its text without the keys of its material, which the open reads apart from it, and where its
/// transport is `dtls` the `dtls/` locator of its address; `false` for one past `row`'s room.
// Out of line: each writer of a row holds a call of it, for the endpoints that have one made.
#[cfg(any(feature = "tls-mbedtls", feature = "tls-rustls"))]
#[inline(never)]
fn make_text(endpoint: &str, row: &mut LocatorText) -> bool {
    use wz_session_core::bounded::push_text;
    use wz_session_core::endpoint::Scheme;

    let view = read_endpoint(endpoint);
    #[cfg(feature = "link-dtls")]
    if let Some(address) = wz_runtime_coop::locator_text::dtls_address_of_tls(&view) {
        return push_text(row, "dtls/").is_ok() && push_text(row, address).is_ok();
    }
    if view.scheme == Scheme::Tls && !view.config.is_empty() {
        return without_material(endpoint, view.config, row).is_some();
    }
    let read = wz_runtime_coop::locator_text::link_text(endpoint, &view).unwrap_or(endpoint);
    push_text(row, read).is_ok()
}

/// No text is made in a build that has no link of material ([`RowText::made`]).
#[cfg(not(any(feature = "tls-mbedtls", feature = "tls-rustls")))]
fn make_text(_: &str, _: &mut LocatorText) -> bool {
    false
}

/// `endpoint`, the text of a `tls/` endpoint whose config is `config`, with the pairs of its config
/// and none its material is read from: those may name files by paths of any
/// length, which are no part of where the link goes. A pair the reading would refuse is kept for
/// it to refuse. Made in `made`; `None` for a text past its room.
#[cfg(any(feature = "tls-mbedtls", feature = "tls-rustls"))]
fn without_material(endpoint: &str, config: &str, made: &mut LocatorText) -> Option<()> {
    use wz_session_core::bounded::push_text;
    use wz_session_core::locator_grammar::{
        config_extent, split_byte, PairRule, TLS_MATERIAL_KEYS, TLS_PSK_KEYS,
    };

    // Up to the `#` before the config.
    let head = endpoint.len().checked_sub(config.len())?.checked_sub(1)?;
    push_text(made, endpoint.get(..head)?).ok()?;
    let mut before = "#";
    for pair in split_byte(config, b';') {
        let material = config_extent(
            pair,
            TLS_MATERIAL_KEYS.and(TLS_PSK_KEYS),
            PairRule::OF_THE_BUILD,
        );
        if material.left || material.malformed {
            push_text(made, before).ok()?;
            push_text(made, pair).ok()?;
            before = ";";
        }
    }
    Some(())
}

/// The open's refusal of the endpoint in row `row` of the list of `role`, for `why`.
fn refused(role: EndpointRole, row: usize, why: Refusal) -> OpenError {
    let refusal = EndpointRefusal::new(role.at(row), why);
    match role {
        EndpointRole::Listen => OpenError::Listen(refusal),
        EndpointRole::Dial => OpenError::Unreachable(refusal),
    }
}

/// What an engine is opened from, a value of no type of the ABI's: the config, which counts the
/// endpoints and holds none of their texts, and where the texts are kept. The open moves the
/// config into the session, where the ABI did not write it there itself
/// (`crate::open_ahead`), and writes the texts into the rows it lends for them before it dials
/// or binds anything.
pub struct OpenInput<'a> {
    /// The session's config, where the ABI wrote it.
    pub config: ValueWritten<'a, CoopConfig>,
    /// The session limits the ABI resolved for the session, which its tables are held to, where
    /// the ABI holds them: the open writes them once, into the session.
    /// `SessionLimits::defaults()` for an ABI that states none.
    pub limits: &'a SessionLimits,
    /// Its endpoints' texts, which the open reads and writes into its rows.
    pub endpoints: OpenEndpoints<'a>,
    /// What a link states apart from the session's, by its endpoint as the config writes it
    /// (`link-settings`), where the ABI keeps it: the open binds each to where `endpoints` lists
    /// it. `None` for a session that states none.
    #[cfg(feature = "link-settings")]
    pub link_settings: Option<&'a wz_session_core::link_settings::LinkStatements>,
    /// What judging `endpoints` found against the batch `config` states
    /// ([`OpenEndpoints::judge`]), judged where the input is built: before the open's frames, so
    /// no reading of a text lies under them.
    pub judged: JudgedTexts,
    /// The block the config and the limits were read into (`crate::open_ahead`), where the ABI took
    /// one before it read them: it outlives this input, whose config is dropped in it where the open
    /// is refused.
    pub ahead: Option<crate::open_ahead::AheadRef<'a>>,
}

impl<'a> OpenInput<'a> {
    /// The input of `config`, written at `place`, under `limits` whose endpoints' texts are `dial`
    /// and `listen`, held as views by the ABI, in the order the session dials and listens on them,
    /// and which joins no group and states no link apart from the session's. The config counts the
    /// lists as they are, so its count is never another list's.
    pub fn of(
        config: CoopConfig,
        place: &'a mut core::mem::MaybeUninit<CoopConfig>,
        limits: &'a SessionLimits,
        dial: &'a [RowText<'a>],
        listen: &'a [RowText<'a>],
    ) -> Self {
        let endpoints = OpenEndpoints {
            dial,
            listen,
            groups: &[],
        };
        let judged = endpoints.judge(TextBatch::of(config.batch_size));
        let config = ValuePlace::new(place).write(CoopConfig {
            endpoints: Counted::of(dial.iter().map(RowText::written)),
            listen: Counted::of(listen.iter().map(RowText::written)),
            groups: 0,
            ..config
        });
        Self::judged(config, limits, endpoints, judged)
    }

    /// The input of a config the ABI wrote itself, whose `endpoints` it had judged before
    /// ([`OpenEndpoints::judge`]): it states no link apart from the session's, and takes no block
    /// ahead. An ABI that states either names it over this one, so an ABI that has no word for a
    /// link's own settings builds beside an engine whose other hosts state them.
    #[inline(always)]
    pub fn judged(
        config: ValueWritten<'a, CoopConfig>,
        limits: &'a SessionLimits,
        endpoints: OpenEndpoints<'a>,
        judged: JudgedTexts,
    ) -> Self {
        Self {
            config,
            limits,
            endpoints,
            #[cfg(feature = "link-settings")]
            link_settings: None,
            judged,
            ahead: None,
        }
    }

    /// This input at `place`, where the open's caller holds it until the engine is assembled of it.
    #[inline(always)]
    pub fn written_at<'p>(
        self,
        place: &'p mut core::mem::MaybeUninit<Self>,
    ) -> ValueWritten<'p, Self> {
        ValuePlace::new(place).write(self)
    }

    /// This input, joining `groups`, which its config counts.
    pub fn joining(mut self, groups: &'a [GroupJoin<&'a str>]) -> Self {
        self.config.groups = groups.len();
        self.endpoints.groups = groups;
        self
    }
}

/// What a host's open reads its session's config from, once: the input, handed to `open`, whose
/// texts are the source's until `open` returns.
pub trait OpenSource {
    /// `open` of the input: the config, which counts the endpoints, and where their texts are.
    fn open_with<R>(self, open: impl FnOnce(OpenInput<'_>) -> R) -> R;
}

#[cfg(test)]
mod tests {
    use super::{EndpointRole, OpenEndpoints, RowText, TextBatch};
    use crate::arena::{ArenaLimit, ArenaRefused};
    use crate::engine::{EndpointAt, EndpointRefusal, OpenError, Refusal};
    use alloc::boxed::Box;
    use alloc::format;
    use alloc::string::String;
    use alloc::vec::Vec;
    use core::ptr::NonNull;
    use wz_runtime_coop::faces::EndpointTexts;
    use wz_session_core::bounded::Arena;
    use wz_session_core::caps::MAX_LOCATOR_LEN;
    use wz_session_core::limit_binding::UnlentRows;

    /// The rows of a session lent `dials` rows to dial and `listens` to listen on, in a test's
    /// own memory, none written.
    fn session_rows(dials: usize, listens: usize) -> EndpointTexts<crate::StatePolicy> {
        const BYTES: usize = 4096;
        #[repr(C, align(16))]
        struct Memory([u8; BYTES]);

        let memory: &'static mut Memory = Box::leak(Box::new(Memory([0; BYTES])));
        // SAFETY: the memory is leaked, so it outlives the arena and every row it lends; it is
        // aligned as an arena's spans start, BYTES long, and used by nothing else.
        let mut arena = unsafe { Arena::over(NonNull::from(memory).cast::<u8>(), BYTES) };
        EndpointTexts::over(
            arena.lend(dials).expect("the memory holds the dial rows"),
            arena
                .lend(listens)
                .expect("the memory holds the listen rows"),
        )
    }

    /// Endpoints whose texts are `dial` and `listen`.
    fn written<'a>(dial: &[&'a str], listen: &[&'a str]) -> Held<'a> {
        let rows = |texts: &[&'a str]| texts.iter().copied().map(RowText::of).collect();
        Held {
            dial: rows(dial),
            listen: rows(listen),
        }
    }

    /// The rows' texts of a list of endpoints to dial and one to listen on, where a test keeps
    /// them.
    struct Held<'a> {
        dial: Vec<RowText<'a>>,
        listen: Vec<RowText<'a>>,
    }

    impl Held<'_> {
        fn endpoints(&self) -> OpenEndpoints<'_> {
            OpenEndpoints {
                dial: &self.dial,
                listen: &self.listen,
                groups: &[],
            }
        }
    }

    /// `endpoints` admitted against `rows` (dials, listens) and written into rows of that count, as
    /// the open admits them before it takes anything and writes them once it has: the rows
    /// written, or the admission's refusal.
    fn admitted(
        held: Held<'_>,
        rows: (usize, usize),
    ) -> Result<EndpointTexts<crate::StatePolicy>, OpenError> {
        let endpoints = held.endpoints();
        endpoints.admit(rows, endpoints.judge(TextBatch::of(u16::MAX)))?;
        let mut texts = session_rows(rows.0, rows.1);
        let Ok(()) = endpoints.write_into(&mut texts);
        Ok(texts)
    }

    /// The texts of a list are written in its order, every endpoint to dial before any to listen
    /// on, each in the rows of its role. Turned red by a list written out of its order, or into
    /// the other role's rows.
    #[test]
    fn the_texts_are_written_in_their_order_in_the_rows_of_their_role() {
        let dial = [
            "tcp/10.0.0.1:7447",
            "tcp/10.0.0.2:7447",
            "tcp/10.0.0.3:7447",
        ];
        let endpoints = written(&dial, &["tcp/0.0.0.0:7448"]);
        let rows = admitted(endpoints, (3, 1)).expect("admitted");
        assert_eq!(rows.text(EndpointRole::Dial, 0), "tcp/10.0.0.1:7447");
        assert_eq!(rows.text(EndpointRole::Dial, 1), "tcp/10.0.0.2:7447");
        assert_eq!(rows.text(EndpointRole::Dial, 2), "tcp/10.0.0.3:7447");
        assert_eq!(rows.text(EndpointRole::Listen, 0), "tcp/0.0.0.0:7448");
    }

    /// Each text is written whole, one with a key its link does not read and one whose form the
    /// reading refuses among them. Turned red by a text cut at such a key, or a refused text cut.
    #[test]
    fn each_text_is_written_whole() {
        let dial = ["tcp/10.0.0.1:7447#other=lo", "tcp/10.0.0.2:7447#tout"];
        let endpoints = written(&dial, &[]);
        let rows = admitted(endpoints, (2, 0)).expect("admitted");
        assert_eq!(rows.text(EndpointRole::Dial, 0), dial[0]);
        assert_eq!(rows.text(EndpointRole::Dial, 1), dial[1]);
    }

    /// A `tls/` endpoint that states a key no reader reads refuses the open, to dial and to listen
    /// on, wherever the key stands beside the checks of the link's material; the keys of that
    /// material, and a key no reader reads of another link, refuse nothing. Turned red by a role
    /// left unjudged, a judgement of the text its material was taken off, or a reading that ends
    /// at the key.
    #[cfg(any(feature = "tls-mbedtls", feature = "tls-rustls"))]
    #[test]
    fn a_sealed_text_that_states_a_key_nothing_reads_refuses_the_open() {
        use wz_session_core::locator_grammar::LinkKey;
        let refusal = |at| EndpointRefusal::new(at, Refusal::KeyUnread);
        for config in [
            "none=lo;verify_name_on_connect=true",
            "verify_name_on_connect=true;none=lo",
            "verify_names_on_connect=true",
            "none=lo;root_ca_certificate=ca.pem",
            "none=lo;enable_mtls=true",
        ] {
            let text = format!("tls/10.0.0.1:7447#{config}");
            assert_eq!(
                admitted(written(&["tcp/10.0.0.2:7447", &text], &[]), (2, 1)).err(),
                Some(OpenError::Unreachable(refusal(EndpointAt::Dial(1)))),
                "{text}"
            );
            assert_eq!(
                admitted(written(&[], &[&text]), (1, 1)).err(),
                Some(OpenError::Listen(refusal(EndpointAt::Listen(0)))),
                "{text}"
            );
        }
        assert!(admitted(written(&["tcp/10.0.0.1:7447#none=lo;tout=5"], &[]), (1, 1)).is_ok());
        if LinkKey::EnableMtls.read_by_the_build() {
            let read = "tls/10.0.0.1:7447#enable_mtls=true;verify_name_on_connect=true";
            assert!(
                admitted(written(&[read], &[read]), (1, 1)).is_ok(),
                "CONTROL"
            );
        }
    }

    /// A `tls/` endpoint whose transport is `dtls` is written as the `dtls/` locator of its
    /// address, to dial and to listen on, and one whose transport is `tls` as its reading reads it.
    /// Turned red by the `tls/` text written whole, which a `dtls/` link's key is not found by.
    #[cfg(feature = "link-dtls")]
    #[test]
    fn a_tls_endpoint_of_the_dtls_transport_is_written_as_its_dtls_locator() {
        const KEY: &str = "psk=000102030405060708090a0b0c0d0e0f;psk_identity=n";
        let dtls = format!("tls/127.0.0.1:7448#{KEY};transport=dtls");
        let stream = format!("tls/127.0.0.1:7447#{KEY};transport=tls");
        let listen = format!("tls/0.0.0.0:7449#transport=dtls;{KEY}");
        let (dial, listen) = ([dtls.as_str(), stream.as_str()], [listen.as_str()]);
        let endpoints = written(&dial, &listen);
        let rows = admitted(endpoints, (2, 1)).expect("admitted");
        assert_eq!(rows.text(EndpointRole::Dial, 0), "dtls/127.0.0.1:7448");
        assert_eq!(rows.text(EndpointRole::Dial, 1), "tls/127.0.0.1:7447");
        assert_eq!(rows.text(EndpointRole::Listen, 0), "dtls/0.0.0.0:7449");
    }

    /// A `dtls/` link's row holds the waits its endpoint states and none of its key, written
    /// `dtls/` or as a `tls/` endpoint of that transport, whose link has no stream to size: the
    /// link reads its waits off the row, to dial and to listen on. Turned red by a row cut at its
    /// config, or by one that holds a key of the material or of a stream's socket.
    #[cfg(all(feature = "link-dtls", feature = "link-times"))]
    #[test]
    fn a_dtls_row_holds_the_waits_of_its_endpoint_and_none_of_its_key() {
        use wz_session_core::link_settings::{LinkRetry, LinkSettings};
        const KEY: &str = "psk=000102030405060708090a0b0c0d0e0f;psk_identity=n";
        const WAITS: &str = "retry_period_init_ms=250;retry_period_max_ms=4000";
        let own = format!("dtls/127.0.0.1:7448#{KEY};{WAITS}");
        let by_transport =
            format!("tls/127.0.0.1:7448#retry_period_init_ms=250;{KEY};transport=dtls;retry_period_max_ms=4000");
        #[cfg(feature = "stream-socket-buffers")]
        let by_transport = format!("{by_transport};so_rcvbuf=65536");
        let dial = [own.as_str(), by_transport.as_str()];
        let rows = admitted(written(&dial, &[own.as_str()]), (2, 1)).expect("admitted");
        for text in [
            rows.text(EndpointRole::Dial, 0),
            rows.text(EndpointRole::Dial, 1),
            rows.text(EndpointRole::Listen, 0),
        ] {
            assert_eq!(text, format!("dtls/127.0.0.1:7448#{WAITS}"));
            let mut stated = LinkSettings::default();
            stated.read_endpoint_config(text);
            assert_eq!(
                stated.retry(),
                Some(LinkRetry {
                    first_ms: 250,
                    most_ms: 4000
                })
            );
        }
    }

    /// A `tls/` endpoint's row holds its locator, its metadata and the keys its link reads, in the
    /// order written, and none of the keys its material is read from, wherever they stand: a
    /// material longer than a row is admitted, one whose other keys are is refused, and a form
    /// the reading refuses is kept to be refused by name. Two endpoints that differ only in their
    /// material are one text, in the rows of their own. Turned red by a key of the material kept
    /// (the first text refused as too long), a key of the link left out, or a refused form cut to
    /// a text that reads.
    #[cfg(any(feature = "tls-mbedtls", feature = "tls-rustls"))]
    #[test]
    fn a_tls_text_is_written_without_the_keys_of_its_material() {
        use super::{read_endpoint, row_text_into, LocatorText};
        use wz_session_core::locator_grammar::{LinkKey, PairRule};

        // A build that makes no link of an endpoint's own material reads none of its keys, so it
        // has none to leave out.
        if !LinkKey::EnableMtls.read_by_the_build() {
            let text = "tls/10.0.0.1:7447#enable_mtls=1";
            let mut row = LocatorText::new();
            assert!(row_text_into(text, &mut row));
            assert_eq!(
                Some(row.as_str()),
                wz_runtime_coop::locator_text::link_text(text, &read_endpoint(text))
            );
            return;
        }
        let path = "d".repeat(MAX_LOCATOR_LEN);
        let mutual = format!(
            "tls/10.0.0.1:7447?rel=1#root_ca_certificate_base64={path};enable_mtls=1;\
             connect_private_key_base64={path};connect_certificate_base64={path}"
        );
        let other = format!("tls/10.0.0.1:7447?rel=1#root_ca_certificate_base64={path}e");
        let dial = [mutual.as_str(), other.as_str()];
        let rows = admitted(written(&dial, &[other.as_str()]), (2, 1)).expect("admitted");
        for row in 0..2 {
            assert_eq!(
                rows.text(EndpointRole::Dial, row),
                "tls/10.0.0.1:7447?rel=1"
            );
        }
        assert_eq!(
            rows.text(EndpointRole::Listen, 0),
            "tls/10.0.0.1:7447?rel=1"
        );

        // The keys the link reads stand between those of its material, where the build reads them.
        #[cfg(feature = "link-settings")]
        {
            let between = format!(
                "tls/10.0.0.1:7447#batch_size=1024;root_ca_certificate_base64={path};\
                 batching=off;verify_name_on_connect=0"
            );
            let dial = [between.as_str()];
            let rows = admitted(written(&dial, &[]), (1, 0)).expect("admitted");
            assert_eq!(
                rows.text(EndpointRole::Dial, 0),
                "tls/10.0.0.1:7447#batch_size=1024;batching=off"
            );
        }

        // Each endpoint reads what was stated for the text the config writes, though one row's text
        // is every one's. Turned red by a statement looked up by the row's text.
        #[cfg(feature = "link-settings")]
        {
            use wz_session_core::link_settings::{LinkSettings, LinkStatements};
            let lease = |ms| LinkSettings::default().with_lease_ms(Some(ms));
            let mut statements = LinkStatements::new();
            statements.state(&mutual, lease(1_000)).expect("a lease");
            statements.state(&other, lease(2_000)).expect("a lease");
            let held = written(&[mutual.as_str(), other.as_str()], &[other.as_str()]);
            let bound = statements.bind(held.endpoints().rows()).expect("room");
            let read = [
                EndpointAt::Dial(0),
                EndpointAt::Dial(1),
                EndpointAt::Listen(0),
            ]
            .map(|at| bound.of(Some(at)));
            assert_eq!(read, [lease(1_000), lease(2_000), lease(2_000)]);
        }

        let long = format!("tls/{}:7447#enable_mtls=1", "h".repeat(MAX_LOCATOR_LEN));
        assert_eq!(
            admitted(written(&[long.as_str()], &[]), (1, 0)).err(),
            Some(OpenError::Unreachable(EndpointRefusal::new(
                EndpointAt::Dial(0),
                Refusal::TextTooLong
            )))
        );
        let mut made = LocatorText::new();
        assert!(row_text_into(
            "tls/10.0.0.1:7447#enable_mtls=1;garbage",
            &mut made
        ));
        let kept = made.as_str();
        assert_eq!(kept, "tls/10.0.0.1:7447#garbage");
        if PairRule::OF_THE_BUILD.is_pico() {
            assert!(wz_runtime_coop::locator_text::link_text(kept, &read_endpoint(kept)).is_none());
        }
        let mut made = LocatorText::new();
        assert!(row_text_into("tls/10.0.0.1:7447", &mut made));
        let bare = made.as_str();
        assert_eq!(bare, "tls/10.0.0.1:7447", "CONTROL");
    }

    /// An endpoint's text is written into its row: as the driver's reading reads it, copied into
    /// the row, and a text the reading makes, a `tls/` endpoint's less its material where the build
    /// reads the material's keys, made in the row; a text past a row's room is refused. Turned red
    /// by a reading copied over a text made in the row, or a text left out of its row.
    #[test]
    fn a_row_s_text_is_written_in_the_row_as_it_is_read() {
        use super::{row_text_into, LocatorText};
        use wz_session_core::locator_grammar::LinkKey;
        let mut row = LocatorText::new();
        assert!(row_text_into("tcp/10.0.0.1:7447", &mut row));
        assert_eq!(row.as_str(), "tcp/10.0.0.1:7447");
        let long = format!("tcp/{}:7447", "h".repeat(MAX_LOCATOR_LEN));
        assert!(!row_text_into(&long, &mut LocatorText::new()));
        if cfg!(any(feature = "tls-mbedtls", feature = "tls-rustls"))
            && LinkKey::EnableMtls.read_by_the_build()
        {
            let mut row = LocatorText::new();
            assert!(row_text_into(
                "tls/10.0.0.1:7447?rel=1#enable_mtls=1",
                &mut row
            ));
            assert_eq!(row.as_str(), "tls/10.0.0.1:7447?rel=1", "made in the row");
        }
    }

    /// The texts to listen on are handed out as the open writes them into their rows: in their
    /// order, each as the reading reads it, and none of the texts to dial. Turned red by a text
    /// handed as the ABI holds it, a dial's text handed, or the texts handed out of order.
    #[test]
    fn the_texts_to_listen_on_are_read_as_they_are_written() {
        let endpoints = written(
            &["tcp/10.0.0.1:7447"],
            &["tcp/0.0.0.0:7448#iface=lo", "udp/0.0.0.0:7449#iface=lo"],
        );
        let mut read = Vec::new();
        endpoints
            .endpoints()
            .read_listens(&mut |text| read.push(String::from(text)));
        assert_eq!(
            read,
            ["tcp/0.0.0.0:7448#iface=lo", "udp/0.0.0.0:7449#iface=lo"]
        );
        let mut none = 0;
        OpenEndpoints::NONE.read_listens(&mut |_| none += 1);
        assert_eq!(none, 0, "endpoints that name none hand nothing");
    }

    /// Endpoints that name none write nothing and are not refused.
    #[test]
    fn no_endpoint_writes_nothing() {
        let rows = admitted(written(&[], &[]), (1, 1)).expect("admitted");
        assert_eq!(rows.text(EndpointRole::Dial, 0), "");
        assert_eq!(rows.text(EndpointRole::Listen, 0), "");
    }

    /// A text longer than a row is refused as the role it is written as, named by its row of its
    /// list: a dial's as an endpoint the session cannot reach, a listen's as one it cannot listen
    /// on. Turned red by the roles swapped in the refusal, or a row named in the other list.
    #[test]
    fn a_text_longer_than_a_row_is_refused_naming_its_role() {
        let long = format!("tcp/127.0.0.1:{}", "7".repeat(MAX_LOCATOR_LEN));
        let dial = [long.as_str()];
        assert_eq!(
            admitted(written(&dial, &[]), (1, 1)).err(),
            Some(OpenError::Unreachable(EndpointRefusal::new(
                EndpointAt::Dial(0),
                Refusal::TextTooLong
            )))
        );
        assert_eq!(
            admitted(written(&[], &dial), (1, 1)).err(),
            Some(OpenError::Listen(EndpointRefusal::new(
                EndpointAt::Listen(0),
                Refusal::TextTooLong
            )))
        );
    }

    /// A refused text is named by its row of its role's list as the config states it, and each
    /// role's rows counted from the first: a listen past the dials is row 0 of the endpoints to
    /// listen on. Turned red by the rows counted across the two roles.
    #[test]
    fn a_refused_text_is_named_by_its_row_of_its_list() {
        let long = format!("tcp/127.0.0.1:{}", "7".repeat(MAX_LOCATOR_LEN));
        let dial = ["tcp/10.0.0.1:7447", long.as_str()];
        let endpoints = written(&dial, &[]);
        assert_eq!(
            admitted(endpoints, (2, 1)).err(),
            Some(OpenError::Unreachable(EndpointRefusal::new(
                EndpointAt::Dial(1),
                Refusal::TextTooLong
            )))
        );
        let dial = ["tcp/10.0.0.1:7447", "tcp/10.0.0.2:7447"];
        let listen = ["tcp/0.0.0.0:7447", long.as_str()];
        assert_eq!(
            admitted(written(&dial, &listen), (2, 2)).err(),
            Some(OpenError::Listen(EndpointRefusal::new(
                EndpointAt::Listen(1),
                Refusal::TextTooLong
            )))
        );
    }

    /// The admission answers the first text it refuses, in the order the open writes them: a
    /// dial's before any listen's, and a text before the row it is past. Turned red by a listen
    /// judged before the dials, or a row counted before its text is judged.
    #[test]
    fn the_first_refused_text_is_the_one_answered() {
        let long = format!("tcp/127.0.0.1:{}", "7".repeat(MAX_LOCATOR_LEN));
        let dial = ["tcp/10.0.0.1:7447", long.as_str()];
        assert_eq!(
            admitted(written(&dial, &[long.as_str()]), (2, 1)).err(),
            Some(OpenError::Unreachable(EndpointRefusal::new(
                EndpointAt::Dial(1),
                Refusal::TextTooLong
            )))
        );
        assert_eq!(
            admitted(written(&dial, &[]), (1, 0)).err(),
            Some(OpenError::Unreachable(EndpointRefusal::new(
                EndpointAt::Dial(1),
                Refusal::TextTooLong
            ))),
            "a text too long is refused as such past the rows too"
        );
    }

    /// A text judged refused after the first row past its role's rows is not the one answered: the
    /// row past the dials' rows comes before every listen and every later dial, as the open writes
    /// them, so the limit of the dials' rows is. Judged where it stands, the same refused text is
    /// answered once the rows hold every text before it. Turned red by a judged text answered
    /// whatever its place, or the rows counted after every text is judged.
    #[test]
    fn a_text_after_the_first_row_past_the_rows_is_not_the_one_answered() {
        let long = format!("tcp/127.0.0.1:{}", "7".repeat(MAX_LOCATOR_LEN));
        let two = ["tcp/10.0.0.1:7447", "tcp/10.0.0.2:7447"];
        let over_dials = Some(OpenError::Arena(ArenaRefused::Limit {
            limit: ArenaLimit::MaxStaticConnect,
            why: UnlentRows::OverCeiling {
                value: 2,
                ceiling: 1,
            },
        }));
        assert_eq!(
            admitted(written(&two, &[long.as_str()]), (1, 1)).err(),
            over_dials
        );
        let three = ["tcp/10.0.0.1:7447", "tcp/10.0.0.2:7447", long.as_str()];
        assert_eq!(
            admitted(written(&three, &[]), (1, 0)).err(),
            Some(OpenError::Arena(ArenaRefused::Limit {
                limit: ArenaLimit::MaxStaticConnect,
                why: UnlentRows::OverCeiling {
                    value: 3,
                    ceiling: 1,
                },
            }))
        );
        assert_eq!(
            admitted(written(&two, &[long.as_str()]), (2, 1)).err(),
            Some(OpenError::Listen(EndpointRefusal::new(
                EndpointAt::Listen(0),
                Refusal::TextTooLong
            ))),
            "CONTROL: the rows hold the dials"
        );
    }

    /// Judging the texts names the first whose row would not hold it, in the order the open writes
    /// them, and none where every row holds its text. Turned red by a judgement that goes on past
    /// the first refused text, or starts with the texts to listen on.
    #[test]
    fn the_judgement_names_the_first_text_its_row_would_not_hold() {
        use super::{FirstRefused, JudgedTexts, TextRefusal};
        let first = |role, row| {
            JudgedTexts(Some(FirstRefused {
                role,
                row,
                why: TextRefusal::TooLong,
            }))
        };
        let long = format!("tcp/127.0.0.1:{}", "7".repeat(MAX_LOCATOR_LEN));
        let longer = format!("{long}7");
        let judge = |held: Held<'_>| held.endpoints().judge(TextBatch::of(u16::MAX));
        let dial = ["tcp/10.0.0.1:7447", long.as_str(), longer.as_str()];
        assert_eq!(
            judge(written(&dial, &[longer.as_str()])),
            first(EndpointRole::Dial, 1)
        );
        assert_eq!(
            judge(written(&dial[..1], &[longer.as_str()])),
            first(EndpointRole::Listen, 0)
        );
        assert_eq!(judge(written(&dial[..1], &dial[..1])), JudgedTexts(None));
    }

    /// A text its row holds made is judged as it is made: the keys of its material take no room of
    /// the row, a made text past the row is too long, and a value of its config its link refuses
    /// refuses it; in a build whose host reads no material by these names each is a key nothing
    /// reads. Turned red by an endpoint with material judged as it is written, or one admitted with
    /// its config unread.
    #[cfg(any(feature = "tls-mbedtls", feature = "tls-rustls"))]
    #[test]
    fn a_made_text_is_judged_as_its_row_holds_it() {
        use super::TextRefusal;
        let read = wz_session_core::locator_grammar::LinkKey::EnableMtls.read_by_the_build();
        let told = |of_read| {
            if read {
                of_read
            } else {
                Some(TextRefusal::KeyUnread)
            }
        };
        let why = |endpoint: &str| {
            let judged = written(&[endpoint], &[])
                .endpoints()
                .judge(TextBatch::of(2048));
            judged.0.map(|first| first.why)
        };
        let path = "p".repeat(MAX_LOCATOR_LEN);
        assert_eq!(
            why(&format!("tls/10.0.0.1:7447#connect_certificate={path}")),
            told(None),
            "its material is no part of the row"
        );
        assert_eq!(
            why(&format!(
                "tls/{}:7447#enable_mtls=1",
                "h".repeat(MAX_LOCATOR_LEN)
            )),
            told(Some(TextRefusal::TooLong))
        );
        #[cfg(feature = "link-settings")]
        for (endpoint, refused) in [
            ("tls/10.0.0.1:7447#batch_size=4096;enable_mtls=1", true),
            ("tls/10.0.0.1:7447#batch_size=1024;enable_mtls=1", false),
        ] {
            let refused = refused.then_some(TextRefusal::ValueRefused);
            assert_eq!(why(endpoint), told(refused), "{endpoint}");
        }
    }

    /// A text past the rows the plan counts for its role is refused under the limit of the role's
    /// rows, by how many the input lists and how many rows there are, to dial and to listen on; the
    /// texts the rows hold are admitted. Turned red by a text admitted past the rows, the rows of
    /// the other role counted, or a refusal that names no limit.
    #[test]
    fn a_text_past_the_last_row_is_refused_under_the_limit_of_its_role() {
        let past = |limit| {
            Some(OpenError::Arena(ArenaRefused::Limit {
                limit,
                why: UnlentRows::OverCeiling {
                    value: 2,
                    ceiling: 1,
                },
            }))
        };
        let two = ["tcp/10.0.0.1:7447", "tcp/10.0.0.2:7447"];
        assert_eq!(
            admitted(written(&two, &[]), (1, 2)).err(),
            past(ArenaLimit::MaxStaticConnect)
        );
        assert_eq!(
            admitted(written(&[], &two), (2, 1)).err(),
            past(ArenaLimit::MaxAdminLocators)
        );
        let rows = admitted(written(&two[..1], &two[1..]), (1, 1)).expect("CONTROL: a row each");
        assert_eq!(rows.text(EndpointRole::Dial, 0), "tcp/10.0.0.1:7447");
        assert_eq!(rows.text(EndpointRole::Listen, 0), "tcp/10.0.0.2:7447");
    }

    /// A text as long as a row is admitted and written whole, and one a byte longer is refused:
    /// the admission's length is the row's. Turned red by an admission that refuses the text a row
    /// holds, or admits one it does not, whose write the open would then not make.
    #[test]
    fn a_text_as_long_as_a_row_is_admitted_and_written_whole() {
        let head = "tcp/127.0.0.1:";
        let full = format!("{head}{}", "7".repeat(MAX_LOCATOR_LEN - head.len()));
        let rows = admitted(written(&[full.as_str()], &[]), (1, 0)).expect("a row's length");
        assert_eq!(rows.text(EndpointRole::Dial, 0), full);
        let past = format!("{full}7");
        assert_eq!(
            admitted(written(&[past.as_str()], &[]), (1, 0)).err(),
            Some(OpenError::Unreachable(EndpointRefusal::new(
                EndpointAt::Dial(0),
                Refusal::TextTooLong
            )))
        );
    }

    /// A text whose config states a batch past the session's, 0, one that is no number, or a
    /// batching word other than `off` is refused by its role and its row as a value its reader
    /// refuses, before any row is written; the session's batch itself, `batching=off`, and
    /// neither, are written. Turned red by a text written with a batch its links were not lent the
    /// bytes of, a batching word left unjudged, or a refusal named by another row.
    #[cfg(feature = "link-settings")]
    #[test]
    fn a_text_stating_a_batch_past_the_sessions_is_refused_by_its_row() {
        use wz_session_core::transport_refusal::DialRefused;
        let bad = Refusal::Locator(DialRefused::BadValue);
        let fits = written(
            &[
                "tcp/10.0.0.1:7447#batch_size=2048",
                "tcp/10.0.0.2:7447#batching=off",
            ],
            &["tcp/0.0.0.0:7447#batch_size=1"],
        );
        let fits = fits.endpoints();
        assert_eq!(fits.admit((2, 1), fits.judge(TextBatch::of(2048))), Ok(()));
        for (dial, listen, at) in [
            (
                &["tcp/10.0.0.1:7447", "tcp/10.0.0.2:7447#batch_size=2049"][..],
                &[][..],
                EndpointAt::Dial(1),
            ),
            (
                &["tcp/10.0.0.1:7447#batch_size=0"][..],
                &[][..],
                EndpointAt::Dial(0),
            ),
            (
                &[][..],
                &["tcp/0.0.0.0:7447#batch_size=2k"][..],
                EndpointAt::Listen(0),
            ),
            (
                &["tcp/10.0.0.1:7447#batching=on"][..],
                &[][..],
                EndpointAt::Dial(0),
            ),
        ] {
            let refusal = EndpointRefusal::new(at, bad);
            let expected = if matches!(at, EndpointAt::Listen(_)) {
                OpenError::Listen(refusal)
            } else {
                OpenError::Unreachable(refusal)
            };
            let held = written(dial, listen);
            let endpoints = held.endpoints();
            let refused = endpoints.admit((2, 1), endpoints.judge(TextBatch::of(2048)));
            assert_eq!(refused, Err(expected), "{dial:?} {listen:?}");
        }
    }

    /// A `dtls/` endpoint is counted with the `udp/` ones a listen binds a datagram port for,
    /// where the build carries that link, and so is a `tls/` one whose transport is `dtls`, the
    /// same link. Turned red by a count that leaves either out, whose port then finds no slots
    /// lent and is refused at the open.
    #[cfg(feature = "link-dtls")]
    #[test]
    fn a_dtls_endpoint_is_counted_as_a_datagram_port() {
        let counted = super::Counted::of([
            "udp/127.0.0.1:7447",
            "dtls/127.0.0.1:7448",
            "tcp/127.0.0.1:7449",
            "tls/127.0.0.1:7450",
            "tls/127.0.0.1:7451#psk_identity=n;transport=dtls",
            "tls/127.0.0.1:7452#psk_identity=dtls;transport=tls",
        ]);
        assert_eq!((counted.count, counted.udp), (6, 3));
    }
}
