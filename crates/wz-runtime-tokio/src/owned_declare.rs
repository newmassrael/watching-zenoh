// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The owned DECLARE / UNDECLARE builders this engine still sends by: its sessions' declarations
//! (Local and Nonlocal wireexpr arms), their retractions, the sequence terminator and a group's
//! announcements and retractions. Every other sender writes its declarations by the session core's
//! one writer (`wz_session_core::lent_control::LentDeclaration`); these stay with the engine that
//! calls them until its exit removes them (docs/size/steps/one-declaration-writer.md, section 5).
//!
//! Every builder takes the `declare-qos-ext` form of the session it builds for
//! ([`DeclareQosExt`]) first: it decides whether the envelope carries the `ext_qos`, and so
//! whether the bytes are zenoh's or zenoh-pico's.

use sce_forge_runtime::codec::CodecError;
use wz_codecs::wire_const;
use wz_codecs::wireexpr::{WireexprOwned, WireexprOwnedVariant};
use wz_codecs::wireexpr_local::WireexprLocalOwned;
use wz_codecs::wireexpr_nonlocal::WireexprNonlocalOwned;
use wz_session_core::declare_ext_qos::{declare_envelope_extensions, declare_envelope_header};
use wz_session_core::policy::DeclareQosExt;
#[cfg(feature = "declare-final")]
use wz_session_core::transport_profile::owned::DeclFinalOwned;
use wz_session_core::transport_profile::owned::{
    DeclKexprOwned, DeclQueryableOwned, DeclSubscriberOwned, DeclTokenOwned, DeclareOwned,
    DeclareOwnedVariant, UndeclKexprOwned, UndeclQueryableOwned, UndeclSubscriberOwned,
    UndeclTokenOwned,
};

/// A `Declare(DeclKexpr)` mapping `mapping_id` to the literal `suffix`. Panics on `mapping_id ==
/// 0`, the literal sentinel.
pub fn build_declare_kexpr(
    form: DeclareQosExt,
    mapping_id: wz_session_core::wire_id::ExprId,
    suffix: &str,
) -> Result<DeclareOwned, CodecError> {
    assert!(
        mapping_id != 0,
        "build_declare_kexpr requires a non-zero mapping id; id=0 is the literal-keyexpr sentinel",
    );
    let suffix_len = Some(suffix.len() as u64);
    Ok(DeclareOwned {
        header: declare_envelope_header(form),
        interest_id: Default::default(),
        extensions: declare_envelope_extensions(form),
        body: DeclareOwnedVariant::CodecZenohDeclKexpr(DeclKexprOwned {
            header: wire_const::D_MID_KEXPR | wire_const::FLAG_D_N,
            id: u64::from(mapping_id),
            keyexpr: WireexprOwned {
                body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                    id: 0,
                    suffix_len: suffix_len.into(),
                    suffix: Some(wz_session_core::codec_owned::owned_string(suffix)?).into(),
                }),
            },
            extensions: Default::default(),
        }),
    })
}

/// A `Declare(DeclSubscriber)` of subscriber `subscriber_id` on `mapping_id` (0 for none) and
/// `suffix`, named in the sender's own table.
pub fn build_declare_subscriber(
    form: DeclareQosExt,
    subscriber_id: u64,
    keyexpr_mapping_id: wz_session_core::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<DeclareOwned, CodecError> {
    let suffix_len = keyexpr_suffix.map(|s| s.len() as u64);
    let suffix_string = keyexpr_suffix
        .map(wz_session_core::codec_owned::owned_string)
        .transpose()?;
    let n_flag = if keyexpr_suffix.is_some() {
        0x20u8
    } else {
        0x00u8
    };
    Ok(DeclareOwned {
        header: declare_envelope_header(form),
        interest_id: Default::default(),
        extensions: declare_envelope_extensions(form),
        body: DeclareOwnedVariant::CodecZenohDeclSubscriber(DeclSubscriberOwned {
            header: wire_const::D_MID_SUBSCRIBER | n_flag,
            id: subscriber_id,
            keyexpr: WireexprOwned {
                body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                    id: keyexpr_mapping_id,
                    suffix_len: suffix_len.into(),
                    suffix: suffix_string.into(),
                }),
            },
            extensions: Default::default(),
        }),
    })
}

/// A `Declare(DeclQueryable)` of queryable `queryable_id` on `mapping_id` (0 for none) and
/// `suffix`, named in the sender's own table.
pub fn build_declare_queryable(
    form: DeclareQosExt,
    queryable_id: u64,
    keyexpr_mapping_id: wz_session_core::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<DeclareOwned, CodecError> {
    let suffix_len = keyexpr_suffix.map(|s| s.len() as u64);
    let suffix_string = keyexpr_suffix
        .map(wz_session_core::codec_owned::owned_string)
        .transpose()?;
    let n_flag = if keyexpr_suffix.is_some() {
        0x20u8
    } else {
        0x00u8
    };
    Ok(DeclareOwned {
        header: declare_envelope_header(form),
        interest_id: Default::default(),
        extensions: declare_envelope_extensions(form),
        body: DeclareOwnedVariant::CodecZenohDeclQueryable(DeclQueryableOwned {
            header: wire_const::D_MID_QUERYABLE | n_flag,
            id: queryable_id,
            keyexpr: WireexprOwned {
                body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                    id: keyexpr_mapping_id,
                    suffix_len: suffix_len.into(),
                    suffix: suffix_string.into(),
                }),
            },
            extensions: Default::default(),
        }),
    })
}

/// Stamp `info` on a built queryable declaration: its `ext_qinfo`, omitted for the default values.
#[cfg(feature = "codec-declare")]
pub fn set_declare_queryable_info(
    declare: &mut DeclareOwned,
    info: wz_session_core::queryable_info::QueryableInfo,
) -> Result<bool, CodecError> {
    let DeclareOwnedVariant::CodecZenohDeclQueryable(d) = &mut declare.body else {
        return Ok(false);
    };
    let present = wz_session_core::held_list::edit_chain(&mut d.extensions, |chain| {
        wz_session_core::queryable_info::set_queryable_info(chain, info)
    })?;
    wz_session_core::ext_nodeid::sync_header_z(&mut d.header, present);
    Ok(present)
}

/// A `Declare(DeclToken)` of token `token_id` on `mapping_id` (0 for none) and `suffix`, named in
/// the sender's own table.
pub fn build_declare_token(
    form: DeclareQosExt,
    token_id: u64,
    keyexpr_mapping_id: wz_session_core::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<DeclareOwned, CodecError> {
    let suffix_len = keyexpr_suffix.map(|s| s.len() as u64);
    let suffix_string = keyexpr_suffix
        .map(wz_session_core::codec_owned::owned_string)
        .transpose()?;
    let n_flag = if keyexpr_suffix.is_some() {
        0x20u8
    } else {
        0x00u8
    };
    Ok(DeclareOwned {
        header: declare_envelope_header(form),
        interest_id: Default::default(),
        extensions: declare_envelope_extensions(form),
        body: DeclareOwnedVariant::CodecZenohDeclToken(DeclTokenOwned {
            header: wire_const::D_MID_TOKEN | n_flag,
            id: token_id,
            keyexpr: WireexprOwned {
                body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                    id: keyexpr_mapping_id,
                    suffix_len: suffix_len.into(),
                    suffix: suffix_string.into(),
                }),
            },
            extensions: Default::default(),
        }),
    })
}

/// The subscriber declaration of [`build_declare_subscriber`] on a key rooted in the PEER's table.
/// Panics on `mapping_id == 0`.
pub fn build_declare_subscriber_nonlocal(
    form: DeclareQosExt,
    subscriber_id: u64,
    keyexpr_mapping_id: wz_session_core::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<DeclareOwned, CodecError> {
    assert!(
        keyexpr_mapping_id != 0,
        "build_declare_subscriber_nonlocal requires a non-zero mapping id; \
         id=0 is the literal-keyexpr sentinel, which is only representable \
         in the Local arm — call build_declare_subscriber instead",
    );
    let suffix_len = keyexpr_suffix.map(|s| s.len() as u64);
    let suffix_string = keyexpr_suffix
        .map(wz_session_core::codec_owned::owned_string)
        .transpose()?;
    let n_flag = if keyexpr_suffix.is_some() {
        0x20u8
    } else {
        0x00u8
    };
    Ok(DeclareOwned {
        header: declare_envelope_header(form),
        interest_id: Default::default(),
        extensions: declare_envelope_extensions(form),
        body: DeclareOwnedVariant::CodecZenohDeclSubscriber(DeclSubscriberOwned {
            header: wire_const::D_MID_SUBSCRIBER | n_flag,
            id: subscriber_id,
            keyexpr: WireexprOwned {
                body: WireexprOwnedVariant::WireexprNonlocal(WireexprNonlocalOwned {
                    id: keyexpr_mapping_id,
                    suffix_len: suffix_len.into(),
                    suffix: suffix_string.into(),
                }),
            },
            extensions: Default::default(),
        }),
    })
}

/// The queryable declaration of [`build_declare_queryable`] on a key rooted in the PEER's table.
/// Panics on `mapping_id == 0`.
pub fn build_declare_queryable_nonlocal(
    form: DeclareQosExt,
    queryable_id: u64,
    keyexpr_mapping_id: wz_session_core::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<DeclareOwned, CodecError> {
    assert!(
        keyexpr_mapping_id != 0,
        "build_declare_queryable_nonlocal requires a non-zero mapping id; \
         id=0 is the literal-keyexpr sentinel — call build_declare_queryable instead",
    );
    let suffix_len = keyexpr_suffix.map(|s| s.len() as u64);
    let suffix_string = keyexpr_suffix
        .map(wz_session_core::codec_owned::owned_string)
        .transpose()?;
    let n_flag = if keyexpr_suffix.is_some() {
        0x20u8
    } else {
        0x00u8
    };
    Ok(DeclareOwned {
        header: declare_envelope_header(form),
        interest_id: Default::default(),
        extensions: declare_envelope_extensions(form),
        body: DeclareOwnedVariant::CodecZenohDeclQueryable(DeclQueryableOwned {
            header: wire_const::D_MID_QUERYABLE | n_flag,
            id: queryable_id,
            keyexpr: WireexprOwned {
                body: WireexprOwnedVariant::WireexprNonlocal(WireexprNonlocalOwned {
                    id: keyexpr_mapping_id,
                    suffix_len: suffix_len.into(),
                    suffix: suffix_string.into(),
                }),
            },
            extensions: Default::default(),
        }),
    })
}

/// The token declaration of [`build_declare_token`] on a key rooted in the PEER's table. Panics on
/// `mapping_id == 0`.
pub fn build_declare_token_nonlocal(
    form: DeclareQosExt,
    token_id: u64,
    keyexpr_mapping_id: wz_session_core::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<DeclareOwned, CodecError> {
    assert!(
        keyexpr_mapping_id != 0,
        "build_declare_token_nonlocal requires a non-zero mapping id; \
         id=0 is the literal-keyexpr sentinel — call build_declare_token instead",
    );
    let suffix_len = keyexpr_suffix.map(|s| s.len() as u64);
    let suffix_string = keyexpr_suffix
        .map(wz_session_core::codec_owned::owned_string)
        .transpose()?;
    let n_flag = if keyexpr_suffix.is_some() {
        0x20u8
    } else {
        0x00u8
    };
    Ok(DeclareOwned {
        header: declare_envelope_header(form),
        interest_id: Default::default(),
        extensions: declare_envelope_extensions(form),
        body: DeclareOwnedVariant::CodecZenohDeclToken(DeclTokenOwned {
            header: wire_const::D_MID_TOKEN | n_flag,
            id: token_id,
            keyexpr: WireexprOwned {
                body: WireexprOwnedVariant::WireexprNonlocal(WireexprNonlocalOwned {
                    id: keyexpr_mapping_id,
                    suffix_len: suffix_len.into(),
                    suffix: suffix_string.into(),
                }),
            },
            extensions: Default::default(),
        }),
    })
}

/// A `Declare(UndeclKexpr)` retracting the mapping `mapping_id`.
pub fn build_undeclare_kexpr(
    form: DeclareQosExt,
    mapping_id: wz_session_core::wire_id::ExprId,
) -> DeclareOwned {
    DeclareOwned {
        header: declare_envelope_header(form),
        interest_id: Default::default(),
        extensions: declare_envelope_extensions(form),
        body: DeclareOwnedVariant::CodecZenohUndeclKexpr(UndeclKexprOwned {
            header: wire_const::D_MID_UNDECL_KEXPR,
            id: u64::from(mapping_id),
            extensions: Default::default(),
        }),
    }
}

/// A `Declare(UndeclSubscriber)` retracting subscriber `subscriber_id` by its id alone.
pub fn build_undeclare_subscriber(form: DeclareQosExt, subscriber_id: u64) -> DeclareOwned {
    DeclareOwned {
        header: declare_envelope_header(form),
        interest_id: Default::default(),
        extensions: declare_envelope_extensions(form),
        body: DeclareOwnedVariant::CodecZenohUndeclSubscriber(UndeclSubscriberOwned {
            header: wire_const::D_MID_UNDECL_SUBSCRIBER,
            id: subscriber_id,
            extensions: Default::default(),
        }),
    }
}

/// A `Declare(UndeclQueryable)` retracting queryable `queryable_id` by its id alone.
pub fn build_undeclare_queryable(form: DeclareQosExt, queryable_id: u64) -> DeclareOwned {
    DeclareOwned {
        header: declare_envelope_header(form),
        interest_id: Default::default(),
        extensions: declare_envelope_extensions(form),
        body: DeclareOwnedVariant::CodecZenohUndeclQueryable(UndeclQueryableOwned {
            header: wire_const::D_MID_UNDECL_QUERYABLE,
            id: queryable_id,
            extensions: Default::default(),
        }),
    }
}

/// The retraction of subscriber `subscriber_id` that also names the key it is held on, `mapping_id`
/// and `suffix`.
pub fn build_undeclare_subscriber_on_wire(
    form: DeclareQosExt,
    subscriber_id: u64,
    mapping_id: wz_session_core::wire_id::ExprId,
    suffix: &str,
) -> Result<DeclareOwned, CodecError> {
    let ext = wz_session_core::declare_ext_keyexpr::build_ext_wireexpr(mapping_id, suffix)?;
    Ok(DeclareOwned {
        header: declare_envelope_header(form),
        interest_id: Default::default(),
        extensions: declare_envelope_extensions(form),
        body: DeclareOwnedVariant::CodecZenohUndeclSubscriber(UndeclSubscriberOwned {
            header: wire_const::D_MID_UNDECL_SUBSCRIBER | 0x80,
            id: subscriber_id,
            extensions: Some(wz_session_core::held_list::one_entry(ext)).into(),
        }),
    })
}

/// The retraction of queryable `queryable_id` that also names the key it is held on, `mapping_id`
/// and `suffix`.
pub fn build_undeclare_queryable_on_wire(
    form: DeclareQosExt,
    queryable_id: u64,
    mapping_id: wz_session_core::wire_id::ExprId,
    suffix: &str,
) -> Result<DeclareOwned, CodecError> {
    let ext = wz_session_core::declare_ext_keyexpr::build_ext_wireexpr(mapping_id, suffix)?;
    Ok(DeclareOwned {
        header: declare_envelope_header(form),
        interest_id: Default::default(),
        extensions: declare_envelope_extensions(form),
        body: DeclareOwnedVariant::CodecZenohUndeclQueryable(UndeclQueryableOwned {
            header: wire_const::D_MID_UNDECL_QUERYABLE | 0x80,
            id: queryable_id,
            extensions: Some(wz_session_core::held_list::one_entry(ext)).into(),
        }),
    })
}

/// A `Declare(UndeclToken)` retracting token `token_id` by its id alone.
pub fn build_undeclare_token(form: DeclareQosExt, token_id: u64) -> DeclareOwned {
    DeclareOwned {
        header: declare_envelope_header(form),
        interest_id: Default::default(),
        extensions: declare_envelope_extensions(form),
        body: DeclareOwnedVariant::CodecZenohUndeclToken(UndeclTokenOwned {
            header: wire_const::D_MID_UNDECL_TOKEN,
            id: token_id,
            extensions: Default::default(),
        }),
    }
}

/// The retraction of token `token_id` that also names the key it is held on, `mapping_id` and
/// `suffix`.
pub fn build_undeclare_token_on_wire(
    form: DeclareQosExt,
    token_id: u64,
    mapping_id: wz_session_core::wire_id::ExprId,
    suffix: &str,
) -> Result<DeclareOwned, CodecError> {
    let ext = wz_session_core::declare_ext_keyexpr::build_ext_wireexpr(mapping_id, suffix)?;
    Ok(DeclareOwned {
        header: declare_envelope_header(form),
        interest_id: Default::default(),
        extensions: declare_envelope_extensions(form),
        body: DeclareOwnedVariant::CodecZenohUndeclToken(UndeclTokenOwned {
            header: wire_const::D_MID_UNDECL_TOKEN | 0x80,
            id: token_id,
            extensions: Some(wz_session_core::held_list::one_entry(ext)).into(),
        }),
    })
}

/// A `Declare(DeclFinal)`, the end of a sequence of declarations.
#[cfg(feature = "declare-final")]
pub fn build_declare_final(form: DeclareQosExt) -> DeclareOwned {
    DeclareOwned {
        header: declare_envelope_header(form),
        interest_id: Default::default(),
        extensions: declare_envelope_extensions(form),
        body: DeclareOwnedVariant::CodecZenohDeclFinal(DeclFinalOwned {
            header: wire_const::D_MID_FINAL,
            extensions: Default::default(),
        }),
    }
}

/// Make a built declaration the answer to interest `interest_id`: its `I` flag and its id.
#[cfg(all(test, feature = "declare-final"))]
fn stamp_interest_reply(declare: &mut DeclareOwned, interest_id: u64) {
    declare.header |= wire_const::FLAG_N_DECLARE_I;
    declare.interest_id = Some(interest_id).into();
}

/// The `Declare(DeclFinal)` that closes the answer to interest `interest_id`.
#[cfg(all(test, feature = "declare-final"))]
pub fn build_declare_final_reply(form: DeclareQosExt, interest_id: u64) -> DeclareOwned {
    let mut declare = build_declare_final(form);
    stamp_interest_reply(&mut declare, interest_id);
    declare
}

/// The `Declare` a session announces the entity `what` by on a multicast group, with id `id`,
/// naming `key`. `SendWireError::FeatureDisabled` for a kind this build has no plane of.
#[cfg_attr(
    not(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token"
    )),
    allow(unused_variables, unused_imports)
)]
pub fn build_group_announcement(
    form: DeclareQosExt,
    what: wz_session_core::declare_form::GroupDeclaration,
    id: u64,
    key: wz_session_core::declare_form::GroupKey<'_>,
) -> Result<DeclareOwned, wz_session_core::send_wire_error::SendWireError> {
    use wz_session_core::declare_form::GroupDeclaration;
    use wz_session_core::send_wire_error::SendWireError;
    let wz_session_core::declare_form::GroupKey { mapping_id, suffix } = key;
    match what {
        #[cfg(feature = "declare-subscriber")]
        GroupDeclaration::Subscriber => {
            build_declare_subscriber(form, id, mapping_id, suffix).map_err(SendWireError::Codec)
        }
        #[cfg(feature = "declare-queryable")]
        GroupDeclaration::Queryable { complete } => {
            build_declare_queryable(form, id, mapping_id, suffix)
                .and_then(|mut declare| {
                    set_declare_queryable_info(
                        &mut declare,
                        wz_session_core::queryable_info::QueryableInfo::local(complete),
                    )?;
                    Ok(declare)
                })
                .map_err(SendWireError::Codec)
        }
        #[cfg(feature = "liveliness-token")]
        GroupDeclaration::Token => {
            build_declare_token(form, id, mapping_id, suffix).map_err(SendWireError::Codec)
        }
        #[cfg(not(all(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "liveliness-token"
        )))]
        _ => Err(SendWireError::FeatureDisabled),
    }
}

/// The retraction of the entity `what` a session announced on a group: id `id`, naming `key`.
/// `SendWireError::FeatureDisabled` for a kind this build has no plane of.
#[cfg_attr(
    not(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token"
    )),
    allow(unused_variables, unused_imports)
)]
pub fn build_group_retraction(
    form: DeclareQosExt,
    what: wz_session_core::declare_form::GroupDeclaration,
    id: u64,
    key: wz_session_core::declare_form::GroupKey<'_>,
) -> Result<DeclareOwned, wz_session_core::send_wire_error::SendWireError> {
    use wz_session_core::declare_form::GroupDeclaration;
    use wz_session_core::send_wire_error::SendWireError;
    let (mapping_id, suffix) = (key.mapping_id, key.suffix.unwrap_or(""));
    match what {
        #[cfg(feature = "declare-subscriber")]
        GroupDeclaration::Subscriber => {
            build_undeclare_subscriber_on_wire(form, id, mapping_id, suffix)
                .map_err(SendWireError::Codec)
        }
        #[cfg(feature = "declare-queryable")]
        GroupDeclaration::Queryable { .. } => {
            build_undeclare_queryable_on_wire(form, id, mapping_id, suffix)
                .map_err(SendWireError::Codec)
        }
        #[cfg(feature = "liveliness-token")]
        GroupDeclaration::Token => build_undeclare_token_on_wire(form, id, mapping_id, suffix)
            .map_err(SendWireError::Codec),
        #[cfg(not(all(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "liveliness-token"
        )))]
        _ => Err(SendWireError::FeatureDisabled),
    }
}
