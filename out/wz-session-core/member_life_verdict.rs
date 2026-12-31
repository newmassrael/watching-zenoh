// SCE-GENERATED — DO NOT EDIT
// source-hash: 3885ccd77aa7fc5e414079dd143ff2a81587c9cb5f97c9a4974419ff921dfff7
// source: member_life_verdict.scxml
// SCE-MAP: member_life_verdict.scxml:13 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="enum")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x3885ccd77aa7fc5e;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MemberLifeVerdict {
    #[default]
    Same = 0,
    SameMissed = 1,
    Unknown = 2,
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
            _ => None,
        }
    }

    /// The name the document declares for this variant.
    pub const fn declared_name(self) -> &'static str {
        match self {
            Self::Same => "same",
            Self::SameMissed => "same_missed",
            Self::Unknown => "unknown",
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