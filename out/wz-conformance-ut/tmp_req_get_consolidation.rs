// SCE-GENERATED — DO NOT EDIT
// source-hash: 2302d7b389cb08ac40a0a74bc752b61c17828ada02039649332a1e52e18da097
// source: tmp_req_get_consolidation.scxml
// SCE-MAP: tmp_req_get_consolidation.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="enum")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x2302d7b389cb08ac;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TmpReqGetConsolidation {
    #[default]
    Auto = 0,
    NoConsolidation = 1,
    Monotonic = 2,
    Latest = 3,
}

#[allow(dead_code)]
impl TmpReqGetConsolidation {
    /// The carrier value this variant declares.
    pub const fn to_underlying(self) -> u8 {
        self as u8
    }

    /// The variant `raw` declares, or `None` — the declared set is closed,
    /// so a value outside it is not a value of this type.
    pub const fn from_underlying(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Auto),
            1 => Some(Self::NoConsolidation),
            2 => Some(Self::Monotonic),
            3 => Some(Self::Latest),
            _ => None,
        }
    }

    /// The name the document declares for this variant.
    pub const fn declared_name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::NoConsolidation => "no_consolidation",
            Self::Monotonic => "monotonic",
            Self::Latest => "latest",
        }
    }
}

/// docs/adr/0108, D1: a value of this enum is a key of a map by the number its
/// document declares for it.
impl ::sce_forge_runtime::portable::MapKey for TmpReqGetConsolidation {
    const ATOMS: usize = 1;
    #[inline]
    fn atom(&self, _at: usize) -> ::sce_forge_runtime::portable::KeyAtom<'_> {
        ::sce_forge_runtime::portable::KeyAtom::Integer(::core::convert::From::from(self.to_underlying()))
    }
}