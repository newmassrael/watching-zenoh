//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/scouting.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). A scout is run by the
// engine (`start_scout` of the session module), which scouts on its own thread until what it
// returns is dropped, where upstream spawns a task on its runtime and terminates it; the types and
// the function are upstream's.
use std::{fmt, ops::Deref};

use zenoh_config::wrappers::Hello;
#[cfg(wz_engine)]
use zenoh_protocol::core::WhatAmI;
use zenoh_protocol::core::WhatAmIMatcher;
use zenoh_result::ZResult;

use crate::{
    api::{
        builders::scouting::ScoutBuilder,
        handlers::{Callback, CallbackParameter, DefaultHandler},
    },
    Config,
};

impl CallbackParameter for Hello {
    type Message<'a> = Self;

    fn from_message(msg: Self::Message<'_>) -> Self {
        msg
    }
}

/// A scout that returns [`Hello`] messages through a callback.
///
/// # Examples
/// ```
/// # #[tokio::main]
/// # async fn main() {
/// use zenoh::config::WhatAmI;
///
/// let scout = zenoh::scout(WhatAmI::Peer | WhatAmI::Router, zenoh::Config::default())
///     .callback(|hello| { println!("{}", hello); })
///     .await
///     .unwrap();
/// # }
/// ```
pub(crate) struct ScoutInner {
    /// What scouts, until it is dropped; `None` when the engine had no socket to scout with.
    #[allow(dead_code)]
    pub(crate) scout_task: Option<Box<dyn Send>>,
}

impl ScoutInner {
    /// Stop scouting.
    ///
    /// # Examples
    /// ```
    /// # #[tokio::main]
    /// # async fn main() {
    /// use zenoh::config::WhatAmI;
    ///
    /// let scout = zenoh::scout(WhatAmI::Peer | WhatAmI::Router, zenoh::Config::default())
    ///     .callback(|hello| { println!("{}", hello); })
    ///     .await
    ///     .unwrap();
    /// scout.stop();
    /// # }
    /// ```
    pub fn stop(self) {
        std::mem::drop(self);
    }
}

impl fmt::Debug for ScoutInner {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("CallbackScout").finish()
    }
}

/// A scout that returns [`Hello`] messages through a [`Handler`](crate::handlers::IntoHandler).
///
/// # Examples
/// ```no_run
/// # #[tokio::main]
/// # async fn main() {
/// use zenoh::config::WhatAmI;
///
/// let receiver = zenoh::scout(WhatAmI::Peer | WhatAmI::Router, zenoh::Config::default())
///     .with(flume::bounded(32))
///     .await
///     .unwrap();
/// while let Ok(hello) = receiver.recv_async().await {
///     println!("{}", hello);
/// }
/// # }
/// ```
#[non_exhaustive]
#[derive(Debug)]
pub struct Scout<Receiver> {
    pub(crate) scout: ScoutInner,
    pub(crate) receiver: Receiver,
}

impl<Receiver> Deref for Scout<Receiver> {
    type Target = Receiver;

    fn deref(&self) -> &Self::Target {
        &self.receiver
    }
}

impl<Receiver> Scout<Receiver> {
    /// Stop scouting.
    ///
    /// # Examples
    /// ```no_run
    /// # #[tokio::main]
    /// # async fn main() {
    /// use zenoh::config::WhatAmI;
    ///
    /// let scout = zenoh::scout(WhatAmI::Router, zenoh::Config::default())
    ///     .with(flume::bounded(32))
    ///     .await
    ///     .unwrap();
    /// let _router = scout.recv_async().await;
    /// scout.stop();
    /// # }
    /// ```
    pub fn stop(self) {
        self.scout.stop()
    }
}

pub(crate) fn _scout(
    what: WhatAmIMatcher,
    config: Config,
    callback: Callback<Hello>,
) -> ZResult<ScoutInner> {
    tracing::trace!("scout({}, {})", what, &config);
    Ok(ScoutInner {
        scout_task: Some(crate::api::session::start_scout(what, &config, callback)?),
    })
}

/// The roles `what` matches, as the bits a Scout asks for them by.
#[cfg(wz_engine)]
pub(crate) fn roles_asked(what: WhatAmIMatcher) -> u8 {
    [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client]
        .into_iter()
        .filter(|role| what.matches(*role))
        .fold(0, |bits, role| bits | role as u8)
}

/// Scout for routers and/or peers.
///
/// [`scout`] spawns a task that periodically sends scout messages and waits for [`Hello`](crate::scouting::Hello) replies.
///
/// Drop the returned [`Scout`] to stop the scouting task.
///
/// # Arguments
///
/// * `what` - The kind of zenoh process to scout for
/// * `config` - The configuration [`crate::Config`] to use for scouting
///
/// # Examples
/// ```no_run
/// # #[tokio::main]
/// # async fn main() {
/// use zenoh::config::WhatAmI;
///
/// let receiver = zenoh::scout(WhatAmI::Peer | WhatAmI::Router, zenoh::Config::default())
///     .await
///     .unwrap();
/// while let Ok(hello) = receiver.recv_async().await {
///     println!("{}", hello);
/// }
/// # }
/// ```
pub fn scout<I: Into<WhatAmIMatcher>, TryIntoConfig>(
    what: I,
    config: TryIntoConfig,
) -> ScoutBuilder<DefaultHandler>
where
    TryIntoConfig: std::convert::TryInto<crate::config::Config> + Send + 'static,
    <TryIntoConfig as std::convert::TryInto<crate::config::Config>>::Error:
        Into<zenoh_result::Error>,
{
    ScoutBuilder {
        what: what.into(),
        config: config.try_into().map_err(|e| e.into()),
        handler: DefaultHandler::default(),
    }
}

#[cfg(all(test, wz_engine))]
mod tests {
    use zenoh_core::Wait;

    use super::roles_asked;
    use crate::{config::WhatAmI, scouting::scout, Config};

    /// A Scout asks for each role its matcher names, by the role's bit on the wire, and for no
    /// other: a node answers one that asks for its own (`wz-capi-coop`, `tests/scout_answer.rs`).
    /// Turned red by a role left out of what is asked, or one asked that was not named.
    #[test]
    fn a_scout_asks_for_the_roles_it_names_alone() {
        assert_eq!(roles_asked(WhatAmI::Router.into()), 0b001);
        assert_eq!(roles_asked(WhatAmI::Peer.into()), 0b010);
        assert_eq!(roles_asked(WhatAmI::Client.into()), 0b100);
        assert_eq!(roles_asked(WhatAmI::Router | WhatAmI::Client), 0b101);
    }

    /// A configuration that cannot be read is the error of the call, and no scout runs.
    #[test]
    fn a_configuration_that_cannot_be_read_is_the_error_of_the_scout() {
        struct Unreadable;
        impl TryFrom<Unreadable> for Config {
            type Error = zenoh_result::Error;

            fn try_from(_: Unreadable) -> Result<Self, Self::Error> {
                Err(zerror!("not a configuration").into())
            }
        }
        let error = scout(WhatAmI::Peer, Unreadable)
            .wait()
            .expect_err("the configuration is the error of the scout");
        assert!(error.to_string().starts_with("not a configuration"));
    }
}
