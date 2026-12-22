// SCE-GENERATED — DO NOT EDIT
// source-hash: 8a18a989de0e68fa511b7b606115e0f4eb3620ca8ad0bfd550fcf430d6255b54
// source: tmp_result.scxml
// SCE-MAP: tmp_result.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="enum")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x8a18a989de0e68fa;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TmpResult {
    #[default]
    Ok = 0,
    Unsupported = 1,
    InvalidArgument = 2,
    UnknownHandle = 3,
    TimedOut = 4,
    Failed = 5,
    ResourcesExhausted = 6,
    TmpVersion = 7,
    StatementMismatch = 8,
    Sequence = 9,
    Malformed = 10,
}

#[allow(dead_code)]
impl TmpResult {
    /// The carrier value this variant declares.
    pub const fn to_underlying(self) -> u8 {
        self as u8
    }

    /// The variant `raw` declares, or `None` — the declared set is closed,
    /// so a value outside it is not a value of this type.
    pub const fn from_underlying(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Ok),
            1 => Some(Self::Unsupported),
            2 => Some(Self::InvalidArgument),
            3 => Some(Self::UnknownHandle),
            4 => Some(Self::TimedOut),
            5 => Some(Self::Failed),
            6 => Some(Self::ResourcesExhausted),
            7 => Some(Self::TmpVersion),
            8 => Some(Self::StatementMismatch),
            9 => Some(Self::Sequence),
            10 => Some(Self::Malformed),
            _ => None,
        }
    }

    /// The name the document declares for this variant.
    pub const fn declared_name(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Unsupported => "unsupported",
            Self::InvalidArgument => "invalid_argument",
            Self::UnknownHandle => "unknown_handle",
            Self::TimedOut => "timed_out",
            Self::Failed => "failed",
            Self::ResourcesExhausted => "resources_exhausted",
            Self::TmpVersion => "tmp_version",
            Self::StatementMismatch => "statement_mismatch",
            Self::Sequence => "sequence",
            Self::Malformed => "malformed",
        }
    }
}

/// docs/adr/0108, D1: a value of this enum is a key of a map by the number its
/// document declares for it.
impl ::sce_forge_runtime::portable::MapKey for TmpResult {
    const ATOMS: usize = 1;
    #[inline]
    fn atom(&self, _at: usize) -> ::sce_forge_runtime::portable::KeyAtom<'_> {
        ::sce_forge_runtime::portable::KeyAtom::Integer(::core::convert::From::from(self.to_underlying()))
    }
}