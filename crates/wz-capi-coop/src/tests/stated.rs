// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a test opens a session from: a config and the texts of the endpoints it dials and listens
//! on, handed to the open as views, as an ABI hands the texts it keeps.

use wz_runtime_coop::ClockSource;
use wz_session_core::entropy::EntropySource;

use crate::{CoopConfig, EngineHold, Session};

/// A test's config of a session and the texts of the endpoints it dials and listens on: what a
/// test opens a session from (`crate::open_source::OpenSource`), its texts handed to the open as
/// views (`crate::open_source::OpenInput::of`), as an ABI hands the texts it keeps. Its config
/// counts the texts at each change, so a count is never another list's.
pub(crate) struct Stated {
    config: CoopConfig,
    dial: Vec<String>,
    listen: Vec<String>,
    /// What the session's links state apart from the session's (`link-settings`).
    #[cfg(feature = "link-settings")]
    statements: wz_session_core::link_settings::LinkStatements,
}

impl Stated {
    /// `config`, dialling and listening on nothing.
    pub(crate) fn of(config: CoopConfig) -> Self {
        Self {
            config,
            dial: Vec::new(),
            listen: Vec::new(),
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
        self.config.endpoints =
            crate::open_source::Counted::of(self.dial.iter().map(String::as_str));
    }

    /// Listen on `texts` in place of what this listened on.
    pub(crate) fn set_listen<T: Into<String>>(&mut self, texts: impl IntoIterator<Item = T>) {
        self.listen = texts.into_iter().map(Into::into).collect();
        self.config.listen =
            crate::open_source::Counted::of(self.listen.iter().map(String::as_str));
    }

    /// The config, its texts let go of: it counts them still.
    pub(crate) fn into_config(self) -> CoopConfig {
        self.config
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

    /// This, speaking `dialect` (`CoopConfig::spoken_in`).
    pub(crate) fn spoken_in(self, dialect: wz_session_core::wire_dialect::WireDialect) -> Self {
        self.with(|config| config.spoken_in(dialect))
    }

    /// The text of the endpoint `at` names: what a refusal of a session opened from this reads
    /// its endpoint as (`EndpointRefusal::reads_as`). Empty for a refusal that names no endpoint,
    /// one named apart from the config, or a row past the last.
    pub(crate) fn endpoint_text(&self, at: crate::EndpointAt) -> &str {
        let text = match at {
            crate::EndpointAt::Dial(row) => self.dials().get(row),
            crate::EndpointAt::Listen(row) => self.listens().get(row),
            // A build without groups refuses a group by its row too, read through the same text.
            crate::EndpointAt::Group(row) => {
                self.config.groups.get(row).map(|group| &group.endpoint)
            }
            _ => None,
        };
        text.map_or("", String::as_str)
    }

    /// The config counting the texts this holds.
    fn recounted(mut self) -> Self {
        self.config.endpoints =
            crate::open_source::Counted::of(self.dial.iter().map(String::as_str));
        self.config.listen =
            crate::open_source::Counted::of(self.listen.iter().map(String::as_str));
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

impl crate::open_source::OpenSource for Stated {
    fn open_with<R>(self, open: impl FnOnce(crate::open_source::OpenInput<'_>) -> R) -> R {
        let dial: Vec<&str> = self.dial.iter().map(String::as_str).collect();
        let listen: Vec<&str> = self.listen.iter().map(String::as_str).collect();
        let input = crate::open_source::OpenInput::of(self.config, &dial, &listen);
        #[cfg(feature = "link-settings")]
        let input = crate::open_source::OpenInput {
            link_settings: self.statements,
            ..input
        };
        open(input)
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
    /// key ids, its arena the allocator's.
    pub(crate) fn open_stated(
        links: L,
        clock: C,
        entropy: impl EntropySource + Send + 'static,
        config: Stated,
    ) -> Result<EngineHold<Self>, crate::OpenError> {
        let policy = crate::engine::resolve_policy(&config);
        Self::open_stated_under(links, clock, entropy, config, policy)
    }

    /// [`Self::open_stated`], the session under `policy`.
    pub(crate) fn open_stated_under(
        links: L,
        clock: C,
        entropy: impl EntropySource + Send + 'static,
        config: Stated,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> Result<EngineHold<Self>, crate::OpenError> {
        Self::open_made_in(
            links,
            clock,
            entropy,
            config,
            policy,
            crate::OpenKeyIds::none(),
            crate::arena::OpenStorage {
                memory: &crate::arena::AllocatorMemory,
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
