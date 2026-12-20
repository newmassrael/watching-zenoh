// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an observer's dispatch owes its peer, kept so that it is sent after the observer is let
//! go.
//!
//! The dispatch of an [`ApplicationLayerObserver`](crate::observer::ApplicationLayerObserver)
//! writes the declarations that answer a peer's interests into the writer it is handed. A send may
//! wait for room on its link, for as long as the link stays full, and the thread that holds the
//! observer meanwhile stops everything that needs it: the drive thread delivers nothing, and a
//! teardown cannot retire what it retracts. So a host hands this as the writer: under the observer
//! each declaration is resolved against the registries it answers from and kept here, and with the
//! observer let go the host sends what was kept ([`OwedReplies::send_declarations`]), in the order it was
//! decided. A query's replies are not here: they are written as each is made, by the queryable's
//! job, which runs with the observer let go.
//!
//! The decision and the send are one step against a retraction: a declaration resolved here must
//! reach the link before a retraction of the same entity that is retired after it. The host holds
//! one lock across both halves, and the teardown of an entity takes the same lock around its
//! retirement and its retraction; this value is what that lock guards, so the lock and what it
//! orders cannot be told apart.

#[cfg(any(
    feature = "liveliness-token",
    feature = "declare-subscriber",
    feature = "declare-queryable"
))]
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

use crate::response_sink::DeclareReplySink;

/// One declaration owed to the peer, resolved when it was decided: what a
/// [`DeclareReplySink`] call carries, owned. One variant per method of the sink, gated as the
/// method is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum OwedDeclaration {
    #[cfg(feature = "liveliness-token")]
    Token {
        token_id: u64,
        keyexpr: String,
        interest_id: u64,
    },
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    Final { interest_id: u64 },
    #[cfg(feature = "declare-subscriber")]
    Subscriber {
        subscriber_id: u64,
        keyexpr: String,
        interest_id: u64,
    },
    #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
    UndeclareSubscriber { subscriber_id: u64 },
    #[cfg(feature = "declare-queryable")]
    Queryable {
        queryable_id: u64,
        keyexpr: String,
        complete: bool,
        interest_id: u64,
    },
}

#[cfg(any(
    feature = "liveliness-token",
    feature = "declare-subscriber",
    feature = "declare-queryable"
))]
impl OwedDeclaration {
    /// The Interest it answers; `None` for a retraction, which answers none.
    fn answers(&self) -> Option<u64> {
        match self {
            #[cfg(feature = "liveliness-token")]
            Self::Token { interest_id, .. } => Some(*interest_id),
            #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
            Self::Final { interest_id } => Some(*interest_id),
            #[cfg(feature = "declare-subscriber")]
            Self::Subscriber { interest_id, .. } => Some(*interest_id),
            #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
            Self::UndeclareSubscriber { .. } => None,
            #[cfg(feature = "declare-queryable")]
            Self::Queryable { interest_id, .. } => Some(*interest_id),
        }
    }
}

/// The declarations an observer's dispatch decided to send, held until they are sent.
///
/// Empty between two dispatches: a host sends what one dispatch decided before it dispatches
/// again.
pub struct OwedReplies {
    /// The declarations, in the order the dispatch resolved them. A cell because the dispatch
    /// hands its writer by shared reference.
    declarations: RefCell<Vec<OwedDeclaration>>,
}

impl OwedReplies {
    /// Nothing owed.
    pub const fn new() -> Self {
        Self {
            declarations: RefCell::new(Vec::new()),
        }
    }

    /// Whether nothing is owed.
    pub fn is_empty(&self) -> bool {
        self.declarations.borrow().is_empty()
    }

    /// How many declarations are owed.
    pub fn declarations_owed(&self) -> usize {
        self.declarations.borrow().len()
    }

    /// Send the owed declarations through `sink`, in order, and owe none after. An answer whose
    /// link refuses a declaration ends there: what is left of it is not sent, its `Final` least of
    /// all, which would tell the peer it was told everything.
    pub fn send_declarations<S: DeclareReplySink>(&mut self, sink: &S) {
        // Without a declaring feature no declaration can be owed (the type has no value) and the
        // sink has nothing to take.
        #[cfg(not(any(
            feature = "liveliness-token",
            feature = "declare-subscriber",
            feature = "declare-queryable"
        )))]
        {
            let _ = sink;
            self.declarations.get_mut().clear();
        }
        #[cfg(any(
            feature = "liveliness-token",
            feature = "declare-subscriber",
            feature = "declare-queryable"
        ))]
        {
            let declarations = self.declarations.get_mut();
            if declarations.is_empty() {
                return;
            }
            // What one dispatch owes leaves as one frame, as an answer written at once would.
            let opened = sink.begin_answer();
            let mut refused: Option<u64> = None;
            for owed in declarations.drain(..) {
                let answers = owed.answers();
                if answers.is_some() && answers == refused {
                    continue;
                }
                let sent = match owed {
                    #[cfg(feature = "liveliness-token")]
                    OwedDeclaration::Token {
                        token_id,
                        keyexpr,
                        interest_id,
                    } => sink.send_declare_token_reply(token_id, &keyexpr, interest_id),
                    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
                    OwedDeclaration::Final { interest_id } => {
                        sink.send_declare_final_reply(interest_id)
                    }
                    #[cfg(feature = "declare-subscriber")]
                    OwedDeclaration::Subscriber {
                        subscriber_id,
                        keyexpr,
                        interest_id,
                    } => sink.send_declare_subscriber_reply(subscriber_id, &keyexpr, interest_id),
                    #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
                    OwedDeclaration::UndeclareSubscriber { subscriber_id } => {
                        sink.send_undeclare_subscriber_reply(subscriber_id)
                    }
                    #[cfg(feature = "declare-queryable")]
                    OwedDeclaration::Queryable {
                        queryable_id,
                        keyexpr,
                        complete,
                        interest_id,
                    } => sink.send_declare_queryable_reply(
                        queryable_id,
                        &keyexpr,
                        complete,
                        interest_id,
                    ),
                };
                if sent.is_err() && answers.is_some() {
                    refused = answers;
                }
            }
            sink.end_answer(opened);
        }
    }

    #[cfg(any(
        feature = "liveliness-token",
        feature = "declare-subscriber",
        feature = "declare-queryable"
    ))]
    fn owe(&self, declaration: OwedDeclaration) {
        self.declarations.borrow_mut().push(declaration);
    }
}

impl Default for OwedReplies {
    fn default() -> Self {
        Self::new()
    }
}

/// The drain's sink while the host decides: each declaration is kept, resolved as the drain
/// resolved it, and nothing is sent.
impl DeclareReplySink for OwedReplies {
    #[cfg(feature = "liveliness-token")]
    fn send_declare_token_reply(
        &self,
        token_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> crate::response_sink::ReplySent {
        self.owe(OwedDeclaration::Token {
            token_id,
            keyexpr: String::from(keyexpr),
            interest_id,
        });
        Ok(())
    }

    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    fn send_declare_final_reply(&self, interest_id: u64) -> crate::response_sink::ReplySent {
        self.owe(OwedDeclaration::Final { interest_id });
        Ok(())
    }

    #[cfg(feature = "declare-subscriber")]
    fn send_declare_subscriber_reply(
        &self,
        subscriber_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> crate::response_sink::ReplySent {
        self.owe(OwedDeclaration::Subscriber {
            subscriber_id,
            keyexpr: String::from(keyexpr),
            interest_id,
        });
        Ok(())
    }

    #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
    fn send_undeclare_subscriber_reply(
        &self,
        subscriber_id: u64,
    ) -> crate::response_sink::ReplySent {
        self.owe(OwedDeclaration::UndeclareSubscriber { subscriber_id });
        Ok(())
    }

    #[cfg(feature = "declare-queryable")]
    fn send_declare_queryable_reply(
        &self,
        queryable_id: u64,
        keyexpr: &str,
        complete: bool,
        interest_id: u64,
    ) -> crate::response_sink::ReplySent {
        self.owe(OwedDeclaration::Queryable {
            queryable_id,
            keyexpr: String::from(keyexpr),
            complete,
            interest_id,
        });
        Ok(())
    }
}

#[cfg(all(test, feature = "declare-subscriber", feature = "declare-undeclare"))]
mod tests {
    use super::*;
    use alloc::vec;

    /// A sink that writes down, in order, each declaration it is handed.
    #[derive(Default)]
    struct Written(RefCell<Vec<OwedDeclaration>>);

    impl DeclareReplySink for Written {
        #[cfg(feature = "liveliness-token")]
        fn send_declare_token_reply(
            &self,
            token_id: u64,
            keyexpr: &str,
            interest_id: u64,
        ) -> crate::response_sink::ReplySent {
            self.0.borrow_mut().push(OwedDeclaration::Token {
                token_id,
                keyexpr: String::from(keyexpr),
                interest_id,
            });
            Ok(())
        }
        #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
        fn send_declare_final_reply(&self, interest_id: u64) -> crate::response_sink::ReplySent {
            self.0
                .borrow_mut()
                .push(OwedDeclaration::Final { interest_id });
            Ok(())
        }
        #[cfg(feature = "declare-subscriber")]
        fn send_declare_subscriber_reply(
            &self,
            subscriber_id: u64,
            keyexpr: &str,
            interest_id: u64,
        ) -> crate::response_sink::ReplySent {
            self.0.borrow_mut().push(OwedDeclaration::Subscriber {
                subscriber_id,
                keyexpr: String::from(keyexpr),
                interest_id,
            });
            Ok(())
        }
        #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
        fn send_undeclare_subscriber_reply(
            &self,
            subscriber_id: u64,
        ) -> crate::response_sink::ReplySent {
            self.0
                .borrow_mut()
                .push(OwedDeclaration::UndeclareSubscriber { subscriber_id });
            Ok(())
        }
    }

    /// What is owed is sent in the order it was decided, through the sink the host hands, and
    /// nothing is sent while it is only owed.
    #[test]
    fn owed_declarations_leave_in_the_order_they_were_decided_and_only_when_sent() {
        let mut owed = OwedReplies::new();
        let _ = owed.send_declare_subscriber_reply(3, "home/temp", 7);
        let _ = owed.send_undeclare_subscriber_reply(4);
        let _ = owed.send_declare_final_reply(7);
        assert_eq!(owed.declarations_owed(), 3, "decided, and kept");
        let written = Written::default();
        owed.send_declarations(&written);
        assert_eq!(
            written.0.into_inner(),
            vec![
                OwedDeclaration::Subscriber {
                    subscriber_id: 3,
                    keyexpr: String::from("home/temp"),
                    interest_id: 7,
                },
                OwedDeclaration::UndeclareSubscriber { subscriber_id: 4 },
                OwedDeclaration::Final { interest_id: 7 },
            ],
            "sent in the order decided"
        );
        assert!(owed.is_empty(), "nothing is owed once sent");
    }

    /// An answer whose link refuses one of its declarations ends there: neither a later
    /// declaration of the same Interest nor its `Final` is sent, while a retraction, which
    /// answers no Interest, and the answer of another Interest are. The CONTROL is the same owed
    /// on a link that takes it. Turned red by `send_declarations` sending on past a refusal, or
    /// leaving out what another Interest is owed.
    #[test]
    fn an_owed_answer_refused_a_declaration_ends_without_its_final() {
        use crate::declare_reply_sink::Recorder;
        let sent = |link: &Recorder| {
            let mut owed = OwedReplies::new();
            for id in [1, 2, 3] {
                let _ = owed.send_declare_subscriber_reply(id, "home/temp", 7);
            }
            let _ = owed.send_undeclare_subscriber_reply(4);
            let _ = owed.send_declare_final_reply(7);
            let _ = owed.send_declare_subscriber_reply(1, "home/temp", 8);
            let _ = owed.send_declare_final_reply(8);
            owed.send_declarations(link);
            assert!(owed.is_empty(), "nothing is owed once sent");
            link.take()
        };
        assert_eq!(sent(&Recorder::default()).len(), 7, "CONTROL");
        let refusing =
            Recorder::refusing("decl 2 ", crate::send_wire_error::SendWireError::Expired);
        assert_eq!(
            sent(&refusing),
            [
                "decl 1 home/temp 7",
                "undecl 4",
                "decl 1 home/temp 8",
                "final 8"
            ]
        );
    }
}
