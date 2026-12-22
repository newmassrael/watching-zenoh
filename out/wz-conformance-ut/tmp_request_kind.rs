// SCE-GENERATED — DO NOT EDIT
// source-hash: af5bd328e802894ebd3da150d0ea22a7e06d8d607de8578b4f6412a88e111d9e
// source: tmp_request_kind.scxml
// SCE-MAP: tmp_request_kind.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="enum")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xaf5bd328e802894e;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TmpRequestKind {
    #[default]
    SESSIONOPEN = 1,
    SESSIONCLOSE = 2,
    SESSIONZID = 3,
    KEYEXPRDECLARE = 10,
    KEYEXPRUNDECLARE = 11,
    PUBLISHERDECLARE = 12,
    PUBLISHERUNDECLARE = 13,
    PUBLISHERPUT = 14,
    PUBLISHERDELETE = 15,
    SESSIONPUT = 16,
    SESSIONDELETE = 17,
    SUBSCRIBERDECLARE = 18,
    SUBSCRIBERUNDECLARE = 19,
    QUERYABLEDECLARE = 30,
    QUERYABLEUNDECLARE = 31,
    QUERYREPLY = 32,
    QUERYEND = 33,
    GET = 34,
    TOKENDECLARE = 40,
    TOKENUNDECLARE = 41,
}

#[allow(dead_code)]
impl TmpRequestKind {
    /// The carrier value this variant declares.
    pub const fn to_underlying(self) -> u8 {
        self as u8
    }

    /// The variant `raw` declares, or `None` — the declared set is closed,
    /// so a value outside it is not a value of this type.
    pub const fn from_underlying(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self::SESSIONOPEN),
            2 => Some(Self::SESSIONCLOSE),
            3 => Some(Self::SESSIONZID),
            10 => Some(Self::KEYEXPRDECLARE),
            11 => Some(Self::KEYEXPRUNDECLARE),
            12 => Some(Self::PUBLISHERDECLARE),
            13 => Some(Self::PUBLISHERUNDECLARE),
            14 => Some(Self::PUBLISHERPUT),
            15 => Some(Self::PUBLISHERDELETE),
            16 => Some(Self::SESSIONPUT),
            17 => Some(Self::SESSIONDELETE),
            18 => Some(Self::SUBSCRIBERDECLARE),
            19 => Some(Self::SUBSCRIBERUNDECLARE),
            30 => Some(Self::QUERYABLEDECLARE),
            31 => Some(Self::QUERYABLEUNDECLARE),
            32 => Some(Self::QUERYREPLY),
            33 => Some(Self::QUERYEND),
            34 => Some(Self::GET),
            40 => Some(Self::TOKENDECLARE),
            41 => Some(Self::TOKENUNDECLARE),
            _ => None,
        }
    }

    /// The name the document declares for this variant.
    pub const fn declared_name(self) -> &'static str {
        match self {
            Self::SESSIONOPEN => "SESSION_OPEN",
            Self::SESSIONCLOSE => "SESSION_CLOSE",
            Self::SESSIONZID => "SESSION_ZID",
            Self::KEYEXPRDECLARE => "KEYEXPR_DECLARE",
            Self::KEYEXPRUNDECLARE => "KEYEXPR_UNDECLARE",
            Self::PUBLISHERDECLARE => "PUBLISHER_DECLARE",
            Self::PUBLISHERUNDECLARE => "PUBLISHER_UNDECLARE",
            Self::PUBLISHERPUT => "PUBLISHER_PUT",
            Self::PUBLISHERDELETE => "PUBLISHER_DELETE",
            Self::SESSIONPUT => "SESSION_PUT",
            Self::SESSIONDELETE => "SESSION_DELETE",
            Self::SUBSCRIBERDECLARE => "SUBSCRIBER_DECLARE",
            Self::SUBSCRIBERUNDECLARE => "SUBSCRIBER_UNDECLARE",
            Self::QUERYABLEDECLARE => "QUERYABLE_DECLARE",
            Self::QUERYABLEUNDECLARE => "QUERYABLE_UNDECLARE",
            Self::QUERYREPLY => "QUERY_REPLY",
            Self::QUERYEND => "QUERY_END",
            Self::GET => "GET",
            Self::TOKENDECLARE => "TOKEN_DECLARE",
            Self::TOKENUNDECLARE => "TOKEN_UNDECLARE",
        }
    }
}

/// docs/adr/0108, D1: a value of this enum is a key of a map by the number its
/// document declares for it.
impl ::sce_forge_runtime::portable::MapKey for TmpRequestKind {
    const ATOMS: usize = 1;
    #[inline]
    fn atom(&self, _at: usize) -> ::sce_forge_runtime::portable::KeyAtom<'_> {
        ::sce_forge_runtime::portable::KeyAtom::Integer(::core::convert::From::from(self.to_underlying()))
    }
}