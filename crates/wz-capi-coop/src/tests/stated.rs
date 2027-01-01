// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a test opens a session from: a config, the texts of the endpoints it dials and listens on,
//! and the groups it joins, handed to the open as views, as an ABI hands what it keeps.

use wz_capi_port::group::GroupJoin;
use wz_runtime_coop::session_runtime::LinksEntropy;
use wz_runtime_coop::ClockSource;
use wz_session_core::limits::SessionLimits;

use crate::{CoopConfig, EngineHold, OpenAsks, Session};

/// A test's config of a session and the texts of the endpoints it dials and listens on: what a
/// test opens a session from (`crate::open_source::OpenSource`), its texts handed to the open as
/// views (`crate::open_source::OpenInput::of`), as an ABI hands the texts it keeps. Its config
/// counts the texts at each change, so a count is never another list's.
pub(crate) struct Stated {
    config: CoopConfig,
    /// What the session's open asks beside its config.
    pub(crate) asks: OpenAsks,
    /// The session limits the session is opened under.
    pub(crate) limits: SessionLimits,
    dial: Vec<String>,
    listen: Vec<String>,
    /// The groups the session joins, which the config counts once the open is handed them.
    pub(crate) groups: Vec<GroupJoin>,
    /// What the session's arena is reserved from.
    memory: crate::arena::AnyMemory,
    /// What the session's links state apart from the session's (`link-settings`).
    #[cfg(feature = "link-settings")]
    statements: wz_session_core::link_settings::LinkStatements,
}

impl Stated {
    /// `config` and `asks`, dialling and listening on nothing, under the build's limits with a
    /// group a test cuts staying lost for the test (`rejoined_after`).
    pub(crate) fn of(config: CoopConfig, asks: OpenAsks) -> Self {
        Self {
            config,
            asks,
            limits: crate::tests::rejoined_after(u32::MAX as usize),
            dial: Vec::new(),
            listen: Vec::new(),
            groups: Vec::new(),
            memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
            #[cfg(feature = "link-settings")]
            statements: wz_session_core::link_settings::LinkStatements::new(),
        }
        .recounted()
    }

    /// This, its config what `change` makes of it: the texts stay, and the config counts them.
    pub(crate) fn with(self, change: impl FnOnce(CoopConfig) -> CoopConfig) -> Self {
        Self {
            config: change(self.config),
            ..self
        }
        .recounted()
    }

    /// This, its open asking what `change` makes of what it asked: the texts stay, and what is asked
    /// counts them.
    pub(crate) fn asking(self, change: impl FnOnce(OpenAsks) -> OpenAsks) -> Self {
        Self {
            asks: change(self.asks),
            ..self
        }
        .recounted()
    }

    /// This, under `limits`.
    pub(crate) fn under(self, limits: SessionLimits) -> Self {
        Self { limits, ..self }
    }

    /// This, its arena over the system's fresh pages, as a host ABI's sessions have theirs
    /// (`crate::arena::HostPages`): the open writes the rows it uses alone, where over the
    /// allocator's bytes it writes each row of every link the build admits. What a test that opens
    /// thousands of sessions opens them from.
    #[cfg(all(
        feature = "group",
        feature = "app-transport",
        any(
            all(feature = "liveliness", feature = "multicast-beside-unicast"),
            all(feature = "push", wz_face_places)
        )
    ))]
    pub(crate) fn over_fresh_pages(self) -> Self {
        Self {
            memory: crate::arena::AnyMemory::of(&crate::arena::HostPages),
            ..self
        }
    }

    /// This, joining `groups` in place of what it joined.
    pub(crate) fn joining(self, groups: impl IntoIterator<Item = GroupJoin>) -> Self {
        Self {
            groups: groups.into_iter().collect(),
            ..self
        }
        .recounted()
    }

    /// The groups as the open is handed them.
    pub(crate) fn group_views(&self) -> Vec<GroupJoin<&str>> {
        self.groups
            .iter()
            .map(|join| join.with_endpoint(String::as_str))
            .collect()
    }

    /// The shape of the session this opens.
    pub(crate) fn shape(&self) -> crate::arena::PlanShape {
        crate::arena::PlanShape::of(&self.config, &self.asks, &self.group_views())
    }

    /// The plan of the arena of the session this opens, under `limits`.
    pub(crate) fn plan(
        &self,
        limits: &SessionLimits,
    ) -> Result<crate::arena::ArenaPlan, crate::arena::ArenaRefused> {
        crate::arena::ArenaPlan::of(&self.config, &self.asks, &self.group_views(), limits)
    }

    /// This, dialling `texts`, in their order, in place of what it dialled.
    pub(crate) fn dial<T: Into<String>>(mut self, texts: impl IntoIterator<Item = T>) -> Self {
        self.set_dial(texts);
        self
    }

    /// This, listening on `texts` in place of what it listened on.
    pub(crate) fn listen<T: Into<String>>(mut self, texts: impl IntoIterator<Item = T>) -> Self {
        self.set_listen(texts);
        self
    }

    /// Dial `texts`, in their order, in place of what this dialled.
    pub(crate) fn set_dial<T: Into<String>>(&mut self, texts: impl IntoIterator<Item = T>) {
        self.dial = texts.into_iter().map(Into::into).collect();
        self.asks.endpoints = crate::open_source::Counted::of(self.dial.iter().map(String::as_str));
    }

    /// Listen on `texts` in place of what this listened on.
    pub(crate) fn set_listen<T: Into<String>>(&mut self, texts: impl IntoIterator<Item = T>) {
        self.listen = texts.into_iter().map(Into::into).collect();
        self.config.listen =
            crate::open_source::Counted::of(self.listen.iter().map(String::as_str));
    }

    /// The config and what its open asks, their texts let go of: they count them still.
    pub(crate) fn into_parts(self) -> (CoopConfig, OpenAsks) {
        (self.config, self.asks)
    }

    /// The texts of the endpoints this dials, in order.
    pub(crate) fn dials(&self) -> &[String] {
        &self.dial
    }

    /// The texts of the endpoints this listens on.
    pub(crate) fn listens(&self) -> &[String] {
        &self.listen
    }

    /// This, its links reading `statements` (`link-settings`).
    #[cfg(feature = "link-settings")]
    pub(crate) fn stating(
        self,
        statements: wz_session_core::link_settings::LinkStatements,
    ) -> Self {
        Self { statements, ..self }
    }

    /// Have this state that each `tcp/` address it listens on of the session's host holds `most`
    /// links at once, or, for `None`, that it states nothing.
    #[cfg(all(
        feature = "link-capacity",
        any(
            all(feature = "connectivity", feature = "push"),
            all(
                feature = "listen-set",
                feature = "query",
                feature = "queryable",
                feature = "threads"
            )
        )
    ))]
    pub(crate) fn hold_at_most(&mut self, most: Option<u16>) {
        use wz_session_core::link_settings::{LinkSettings, LinkStatements};
        let mut statements = LinkStatements::new();
        statements
            .state(
                self.listen
                    .first()
                    .map_or(&format!("tcp/{}:0", super::sim::SESSION_HOST), |at| at),
                LinkSettings::default().with_max_links(most),
            )
            .expect("a count of links is a statement");
        self.statements = statements;
    }

    /// This, speaking `dialect`.
    #[cfg(any(
        wz_initial_final,
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "liveliness"
    ))]
    pub(crate) fn spoken_in(
        self,
        wire_dialect: wz_session_core::wire_dialect::WireDialect,
    ) -> Self {
        self.with(|config| CoopConfig {
            wire_dialect,
            ..config
        })
    }

    /// This, its close telling the peer of each link where `tells` (`close-tells-peers`).
    pub(crate) fn telling(self, tells: bool) -> Self {
        self.with(|mut config| {
            config.tx_queue.tells_its_end = tells;
            config
        })
    }

    /// The text of the endpoint `at` names: what a refusal of a session opened from this reads
    /// its endpoint as (`EndpointRefusal::reads_as`). Empty for a refusal that names no endpoint,
    /// one named apart from the config, or a row past the last.
    pub(crate) fn endpoint_text(&self, at: crate::EndpointAt) -> &str {
        let text = match at {
            crate::EndpointAt::Dial(row) => self.dials().get(row),
            crate::EndpointAt::Listen(row) => self.listens().get(row),
            // A build without groups refuses a group by its row too, read through the same text.
            crate::EndpointAt::Group(row) => self.groups.get(row).map(|group| &group.endpoint),
            _ => None,
        };
        text.map_or("", String::as_str)
    }

    /// The config counting the texts this holds.
    fn recounted(mut self) -> Self {
        self.asks.endpoints = crate::open_source::Counted::of(self.dial.iter().map(String::as_str));
        self.config.listen =
            crate::open_source::Counted::of(self.listen.iter().map(String::as_str));
        self.config.groups = self.groups.len();
        self
    }
}

impl core::ops::Deref for Stated {
    type Target = CoopConfig;

    fn deref(&self) -> &CoopConfig {
        &self.config
    }
}

impl core::ops::DerefMut for Stated {
    fn deref_mut(&mut self) -> &mut CoopConfig {
        &mut self.config
    }
}

impl Stated {
    /// `open` of the input whose config and limits are written at `places`, as an ABI writes what it
    /// reads (`crate::open_ahead`).
    pub(crate) fn open_read_to<Room, R>(
        self,
        places: crate::open_ahead::ReadPlaces<'_, Room>,
        open: impl FnOnce(crate::open_source::OpenInput<'_>) -> R,
    ) -> R {
        use crate::open_source::RowText;
        // The views are the test's, so a heap that refuses the open refuses none of them.
        let (dial, listen, groups) = super::redial_heap::unrefused(|| {
            let dial: Vec<_> = self.dial.iter().map(|text| RowText::of(text)).collect();
            let listen: Vec<_> = self.listen.iter().map(|text| RowText::of(text)).collect();
            let groups: Vec<GroupJoin<&str>> = self
                .groups
                .iter()
                .map(|join| join.with_endpoint(String::as_str))
                .collect();
            (dial, listen, groups)
        });
        let ahead = places.ahead;
        let places = places.lent();
        let input = crate::open_source::OpenInput::of(
            self.config,
            self.asks,
            places.config,
            places.limits.write(self.limits),
            &dial,
            &listen,
        )
        .joining(&groups);
        let input = crate::open_source::OpenInput { ahead, ..input };
        #[cfg(feature = "link-settings")]
        let input = crate::open_source::OpenInput {
            link_settings: Some(&self.statements),
            ..input
        };
        open(input)
    }
}

impl crate::open_source::OpenSource for Stated {
    fn open_with<R>(self, open: impl FnOnce(crate::open_source::OpenInput<'_>) -> R) -> R {
        let mut limits = core::mem::MaybeUninit::uninit();
        let mut config = core::mem::MaybeUninit::uninit();
        self.open_read_to(
            crate::open_ahead::ReadPlaces::<()>::apart(
                &mut limits,
                &mut config,
                &mut core::mem::MaybeUninit::uninit(),
            ),
            open,
        )
    }
}

impl<
        L: crate::CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: wz_capi_port::EngineCallbacks,
    > Session<L, C, Abi>
{
    /// The open of `config` over `links` by the one way a session is opened
    /// (`Session::open_made_in`): under the policies a session resolves by default, holding no
    /// key ids, its arena from the memory `config` states, the allocator's by default.
    pub(crate) fn open_stated(
        links: L,
        clock: C,
        entropy: <L as LinksEntropy>::Source,
        config: Stated,
    ) -> Result<EngineHold<Self>, crate::OpenError> {
        let policy = crate::engine::resolve_policy(&config);
        Self::open_stated_under(links, clock, entropy, config, policy)
    }

    /// [`Self::open_stated`], the session under `policy`.
    pub(crate) fn open_stated_under(
        links: L,
        clock: C,
        entropy: <L as LinksEntropy>::Source,
        config: Stated,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> Result<EngineHold<Self>, crate::OpenError> {
        let memory = config.memory;
        Self::open_made_in(
            links,
            clock,
            entropy,
            config,
            policy,
            crate::OpenKeyIds::none(),
            crate::arena::OpenStorage {
                memory,
                plan: crate::arena::PlanFrom::config(),
            },
        )
    }
}

/// The locators `engine` listens on, as bound (`Session::listening`).
#[cfg(feature = "listen")]
pub(crate) fn listened<
    L: crate::CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: wz_capi_port::EngineCallbacks,
>(
    engine: &Session<L, C, Abi>,
) -> Vec<String> {
    let mut bound = Vec::new();
    engine.listening(|at| bound.push(at.to_string()));
    bound
}

/// An input hands the open the limits where the ABI holds them, and the open holds the session to
/// those. Turned red by an input that takes a copy of them, or an open that writes another's.
#[cfg(feature = "std")]
#[test]
fn the_open_is_handed_the_limits_where_the_abi_holds_them() {
    let stated = crate::tests::client_config();
    let mut config = core::mem::MaybeUninit::uninit();
    let input = crate::open_source::OpenInput::of(
        stated.config,
        stated.asks,
        &mut config,
        &stated.limits,
        &[],
        &[],
    );
    assert!(core::ptr::eq(input.limits, &stated.limits));
}

/// An input counts the groups it is handed to join in its config, over any count the config came
/// with, and one handed none counts none. Turned red by an input that keeps the config's own
/// count, by which the open would lay out rows for groups it was not handed.
#[test]
fn an_input_counts_the_groups_it_joins() {
    let mut stated = crate::tests::client_config();
    stated.config.groups = 7;
    let mut config = core::mem::MaybeUninit::uninit();
    let none = crate::open_source::OpenInput::of(
        stated.config,
        stated.asks,
        &mut config,
        &stated.limits,
        &[],
        &[],
    );
    assert_eq!((none.config.groups, none.endpoints.groups.len()), (0, 0));

    let text = "udp/239.7.7.7:7447#iface=lan7";
    let joins = [GroupJoin {
        endpoint: text,
        profile: wz_capi_port::group::GroupProfile {
            lease_ms: 10_000,
            join_interval_ms: 2_500,
            max_sessions: None,
            seq_num_res: wz_session_core::policy::SnResolution::Bits32,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
        },
        is_shm: false,
        declarations: wz_capi_port::group::GroupDeclarations::Entities,
        slot: None,
        loopback: None,
    }];
    let joining = none.joining(&joins);
    assert_eq!(joining.config.groups, 1);
    assert_eq!(joining.endpoints.groups[0].endpoint, text);
}
