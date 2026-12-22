// SCE-GENERATED — DO NOT EDIT
// source-hash: 8a8de4c3d27089eb31486fde031426a0ae37f06688acbeaf757fe20186ad2274
// source: tmp_upper_message_kind.scxml
// SCE-MAP: tmp_upper_message_kind.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="enum")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x8a8de4c3d27089eb;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TmpUpperMessageKind {
    #[default]
    HelloReply = 2,
    Confirm = 4,
    Indication = 5,
    ObservationsLost = 8,
}

#[allow(dead_code)]
impl TmpUpperMessageKind {
    /// The carrier value this variant declares.
    pub const fn to_underlying(self) -> u8 {
        self as u8
    }

    /// The variant `raw` declares, or `None` — the declared set is closed,
    /// so a value outside it is not a value of this type.
    pub const fn from_underlying(raw: u8) -> Option<Self> {
        match raw {
            2 => Some(Self::HelloReply),
            4 => Some(Self::Confirm),
            5 => Some(Self::Indication),
            8 => Some(Self::ObservationsLost),
            _ => None,
        }
    }

    /// The name the document declares for this variant.
    pub const fn declared_name(self) -> &'static str {
        match self {
            Self::HelloReply => "hello_reply",
            Self::Confirm => "confirm",
            Self::Indication => "indication",
            Self::ObservationsLost => "observations_lost",
        }
    }
}

/// docs/adr/0108, D1: a value of this enum is a key of a map by the number its
/// document declares for it.
impl ::sce_forge_runtime::portable::MapKey for TmpUpperMessageKind {
    const ATOMS: usize = 1;
    #[inline]
    fn atom(&self, _at: usize) -> ::sce_forge_runtime::portable::KeyAtom<'_> {
        ::sce_forge_runtime::portable::KeyAtom::Integer(::core::convert::From::from(self.to_underlying()))
    }
}