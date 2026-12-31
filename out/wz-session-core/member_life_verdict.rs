// SCE-GENERATED — DO NOT EDIT
// source-hash: b7ae37610a9968c8e77954a6a3f8d2e7b7c6827afe53a522bd34731821912002
// source: member_life_verdict.scxml
// SCE-MAP: member_life_verdict.scxml:16 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="enum")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xb7ae37610a9968c8;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MemberLifeVerdict {
    #[default]
    Same = 0,
    SameMissed = 1,
    Unknown = 2,
    SameSkipped = 3,
    Other = 4,
    Before = 5,
    UnknownAgain = 6,
    UnknownNamed = 7,
}

#[allow(dead_code)]
impl MemberLifeVerdict {
    /// The carrier value this variant declares.
    pub const fn to_underlying(self) -> u8 {
        self as u8
    }

    /// The variant `raw` declares, or `None` — the declared set is closed,
    /// so a value outside it is not a value of this type.
    pub const fn from_underlying(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Same),
            1 => Some(Self::SameMissed),
            2 => Some(Self::Unknown),
            3 => Some(Self::SameSkipped),
            4 => Some(Self::Other),
            5 => Some(Self::Before),
            6 => Some(Self::UnknownAgain),
            7 => Some(Self::UnknownNamed),
            _ => None,
        }
    }

    /// The name the document declares for this variant.
    pub const fn declared_name(self) -> &'static str {
        match self {
            Self::Same => "same",
            Self::SameMissed => "same_missed",
            Self::Unknown => "unknown",
            Self::SameSkipped => "same_skipped",
            Self::Other => "other",
            Self::Before => "before",
            Self::UnknownAgain => "unknown_again",
            Self::UnknownNamed => "unknown_named",
        }
    }
}

/// docs/adr/0108, D1: a value of this enum is a key of a map by the number its
/// document declares for it.
impl ::sce_forge_runtime::portable::MapKey for MemberLifeVerdict {
    const ATOMS: usize = 1;
    #[inline]
    fn atom(&self, _at: usize) -> ::sce_forge_runtime::portable::KeyAtom<'_> {
        ::sce_forge_runtime::portable::KeyAtom::Integer(::core::convert::From::from(self.to_underlying()))
    }
}