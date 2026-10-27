//! Original MemoryControl ordinary selectors, creator operations and checked layout inputs.
//! The wire carries intent only; the kernel retains the owner, namespace and mapping facts.
use crate::{
    kernel_abi::{HandleType, KernelStatus, MemoryControlAddressSpaceIdentity, RawHandle},
    memory_security::MemorySecurityClass,
};

pub const MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS: usize = 15;
const ORDINARY_USER_LIMIT: u64 = 1 << 38;
const PAGE_BYTES: u64 = 4096;
const WINDOW_SLOT_COUNT: u64 = 16;
pub const MAX_ORDINARY_INITIAL_BULK_WINDOWS: usize = 2;
pub const MEMORY_CONTROL_ORDINARY_WINDOW_ACTION: u64 = 6;
pub const MEMORY_CONTROL_ORDINARY_FILL_ACTION: u64 = 7;
pub const MEMORY_CONTROL_ORDINARY_SEAL_OUTPUT_ACTION: u64 = 8;
pub const MEMORY_CONTROL_ORDINARY_PREPARE_LAYOUT_ACTION: u64 = 9;
pub const MEMORY_CONTROL_ORDINARY_PREPARE_PAGE_ACTION: u64 = 10;
pub const MEMORY_CONTROL_ORDINARY_SEAL_LAYOUT_ACTION: u64 = 11;

/// Legacy request retained temporarily for old callers. The ordinary descriptor no longer
/// routes action 6 through this eight-word representation.
pub const MEMORY_CONTROL_ORDINARY_INITIAL_STACK_ACTION: u64 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlOrdinaryStackRequest {
    pub creator_key: u64,
    pub base: u64,
    pub pages: u64,
    pub guard_low_pages: u64,
    pub guard_high_pages: u64,
}

impl MemoryControlOrdinaryStackRequest {
    pub fn validate(self) -> Result<(), KernelStatus> {
        if self.creator_key == 0
            || self.base % PAGE_BYTES != 0
            || self.pages == 0
            || self.guard_low_pages == 0
            || self.guard_high_pages == 0
        {
            return Err(invalid());
        }
        checked_user_span(
            self.base,
            self.pages,
            self.guard_low_pages,
            self.guard_high_pages,
        )
    }

    pub const fn words(self) -> [u64; 8] {
        [
            MEMORY_CONTROL_ORDINARY_INITIAL_STACK_ACTION,
            self.creator_key,
            self.base,
            self.pages,
            self.guard_low_pages,
            self.guard_high_pages,
            0,
            0,
        ]
    }

    pub fn from_words(words: &[u64]) -> Result<Self, KernelStatus> {
        if words.len() != 8
            || words[0] != MEMORY_CONTROL_ORDINARY_INITIAL_STACK_ACTION
            || words[6] != 0
            || words[7] != 0
        {
            return Err(invalid());
        }
        let request = Self {
            creator_key: words[1],
            base: words[2],
            pages: words[3],
            guard_low_pages: words[4],
            guard_high_pages: words[5],
        };
        request.validate()?;
        Ok(request)
    }
}

#[repr(u64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryControlOrdinaryAction {
    Validate = 1,
    Begin = 2,
    Query = 3,
    Cancel = 4,
    Acknowledge = 5,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlOrdinaryRequest {
    pub action: MemoryControlOrdinaryAction,
    pub reply: RawHandle,
    pub creator_key: u64,
    pub launch: u64,
    pub caller_local_la: RawHandle,
    pub assembly_revision: u64,
    pub package_instance: u64,
}

impl MemoryControlOrdinaryRequest {
    pub fn validate(self) -> Result<(), KernelStatus> {
        let selector = self
            .reply
            .decode()
            .is_some_and(|p| p.kind == HandleType::Reply)
            && self.launch != 0
            && self
                .caller_local_la
                .decode()
                .is_some_and(|p| p.kind == HandleType::LaunchAuthority)
            && self.assembly_revision != 0
            && self.package_instance != 0;
        let held = self.creator_key != 0
            && self.reply == RawHandle::INVALID
            && self.launch == 0
            && self.caller_local_la == RawHandle::INVALID
            && self.assembly_revision == 0
            && self.package_instance == 0;
        let valid = match self.action {
            MemoryControlOrdinaryAction::Validate => self.creator_key == 0 && selector,
            MemoryControlOrdinaryAction::Begin => self.creator_key != 0 && selector,
            MemoryControlOrdinaryAction::Query => held || (self.creator_key == 0 && selector),
            MemoryControlOrdinaryAction::Cancel | MemoryControlOrdinaryAction::Acknowledge => held,
        };
        if valid {
            Ok(())
        } else {
            Err(invalid())
        }
    }

    pub const fn words(self) -> [u64; MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS] {
        [
            self.action as u64,
            self.reply.raw(),
            self.creator_key,
            self.launch,
            self.caller_local_la.raw(),
            self.assembly_revision,
            self.package_instance,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ]
    }

    pub fn from_words(words: &[u64]) -> Result<Self, KernelStatus> {
        if words.len() != MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS
            || words[7..].iter().any(|word| *word != 0)
        {
            return Err(invalid());
        }
        let action = match words[0] {
            1 => MemoryControlOrdinaryAction::Validate,
            2 => MemoryControlOrdinaryAction::Begin,
            3 => MemoryControlOrdinaryAction::Query,
            4 => MemoryControlOrdinaryAction::Cancel,
            5 => MemoryControlOrdinaryAction::Acknowledge,
            _ => return Err(invalid()),
        };
        let request = Self {
            action,
            reply: RawHandle::from_raw_unchecked(words[1]),
            creator_key: words[2],
            launch: words[3],
            caller_local_la: RawHandle::from_raw_unchecked(words[4]),
            assembly_revision: words[5],
            package_instance: words[6],
        };
        request.validate()?;
        Ok(request)
    }
}

#[repr(u64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryControlOrdinaryWindowKind {
    OutputRO = 1,
    OutputRX = 2,
    PrivateImage = 3,
    ZeroedPrivate = 4,
    Stack = 5,
}

impl MemoryControlOrdinaryWindowKind {
    fn from_raw(raw: u64) -> Result<Self, KernelStatus> {
        match raw {
            1 => Ok(Self::OutputRO),
            2 => Ok(Self::OutputRX),
            3 => Ok(Self::PrivateImage),
            4 => Ok(Self::ZeroedPrivate),
            5 => Ok(Self::Stack),
            _ => Err(invalid()),
        }
    }
}

/// One canonical mapping slot in the ordinary initial layout. Hash words are the raw 32-byte
/// commitment in little-endian word order; only sealed Output windows carry a nonzero hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlOrdinaryWindowRequest {
    pub creator_key: u64,
    pub slot: u64,
    pub kind: MemoryControlOrdinaryWindowKind,
    pub base: u64,
    pub pages: u64,
    pub guard_low_pages: u64,
    pub guard_high_pages: u64,
    pub hash: [u64; 4],
    pub security_class: MemorySecurityClass,
}

impl MemoryControlOrdinaryWindowRequest {
    pub fn validate(self) -> Result<(), KernelStatus> {
        if self.creator_key == 0 || self.slot >= WINDOW_SLOT_COUNT || self.pages == 0 {
            return Err(invalid());
        }
        let hash_present = self.hash.iter().any(|word| *word != 0);
        match self.kind {
            MemoryControlOrdinaryWindowKind::OutputRO
            | MemoryControlOrdinaryWindowKind::OutputRX => {
                if self.base != 0
                    || self.guard_low_pages != 0
                    || self.guard_high_pages != 0
                    || !hash_present
                    || self.security_class != MemorySecurityClass::Ordinary
                {
                    return Err(invalid());
                }
            }
            MemoryControlOrdinaryWindowKind::PrivateImage
            | MemoryControlOrdinaryWindowKind::ZeroedPrivate => {
                if self.base == 0
                    || self.base % PAGE_BYTES != 0
                    || self.guard_low_pages != 0
                    || self.guard_high_pages != 0
                    || hash_present
                {
                    return Err(invalid());
                }
                checked_user_span(self.base, self.pages, 0, 0)?;
            }
            MemoryControlOrdinaryWindowKind::Stack => {
                if self.base == 0
                    || self.base % PAGE_BYTES != 0
                    || self.guard_low_pages == 0
                    || self.guard_high_pages == 0
                    || hash_present
                {
                    return Err(invalid());
                }
                checked_user_span(
                    self.base,
                    self.pages,
                    self.guard_low_pages,
                    self.guard_high_pages,
                )?;
            }
        }
        Ok(())
    }

    pub fn words(self) -> Result<[u64; MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS], KernelStatus> {
        self.validate()?;
        Ok([
            MEMORY_CONTROL_ORDINARY_WINDOW_ACTION,
            self.creator_key,
            self.slot,
            self.kind as u64,
            self.base,
            self.pages,
            self.guard_low_pages,
            self.guard_high_pages,
            self.hash[0],
            self.hash[1],
            self.hash[2],
            self.hash[3],
            u64::from(self.security_class.raw()),
            0,
            0,
        ])
    }

    pub fn from_words(words: &[u64]) -> Result<Self, KernelStatus> {
        require_action(words, 6)?;
        require_zero_tail(words, 13)?;
        let request = Self {
            creator_key: words[1],
            slot: words[2],
            kind: MemoryControlOrdinaryWindowKind::from_raw(words[3])?,
            base: words[4],
            pages: words[5],
            guard_low_pages: words[6],
            guard_high_pages: words[7],
            hash: [words[8], words[9], words[10], words[11]],
            security_class: MemorySecurityClass::from_raw(words[12])
                .ok_or_else(invalid)?,
        };
        request.validate()?;
        Ok(request)
    }
}

/// Fill one page from caller staging memory, or request an all-zero page with VA/bytes=0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlOrdinaryFillRequest {
    pub creator_key: u64,
    pub slot: u64,
    pub page_index: u64,
    pub staging_va: u64,
    pub bytes: u64,
}

impl MemoryControlOrdinaryFillRequest {
    pub fn validate(self) -> Result<(), KernelStatus> {
        if self.creator_key == 0 || self.slot >= WINDOW_SLOT_COUNT {
            return Err(invalid());
        }
        if self.staging_va == 0 && self.bytes == 0 {
            return Ok(());
        }
        if self.staging_va == 0 || self.bytes == 0 || self.bytes > PAGE_BYTES {
            return Err(invalid());
        }
        let end = self
            .staging_va
            .checked_add(self.bytes)
            .ok_or_else(invalid)?;
        if self.staging_va >= ORDINARY_USER_LIMIT || end > ORDINARY_USER_LIMIT {
            return Err(invalid());
        }
        Ok(())
    }

    pub fn words(self) -> Result<[u64; MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS], KernelStatus> {
        self.validate()?;
        Ok([
            MEMORY_CONTROL_ORDINARY_FILL_ACTION,
            self.creator_key,
            self.slot,
            self.page_index,
            self.staging_va,
            self.bytes,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ])
    }

    pub fn from_words(words: &[u64]) -> Result<Self, KernelStatus> {
        require_action(words, 7)?;
        require_zero_tail(words, 6)?;
        let request = Self {
            creator_key: words[1],
            slot: words[2],
            page_index: words[3],
            staging_va: words[4],
            bytes: words[5],
        };
        request.validate()?;
        Ok(request)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlOrdinarySealOutputRequest {
    pub creator_key: u64,
    pub slot: u64,
}

impl MemoryControlOrdinarySealOutputRequest {
    pub fn validate(self) -> Result<(), KernelStatus> {
        if self.creator_key == 0 || self.slot >= WINDOW_SLOT_COUNT {
            return Err(invalid());
        }
        Ok(())
    }

    pub fn words(self) -> Result<[u64; MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS], KernelStatus> {
        self.validate()?;
        let mut words = [0; MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS];
        words[0] = MEMORY_CONTROL_ORDINARY_SEAL_OUTPUT_ACTION;
        words[1] = self.creator_key;
        words[2] = self.slot;
        Ok(words)
    }

    pub fn from_words(words: &[u64]) -> Result<Self, KernelStatus> {
        require_action(words, 8)?;
        require_zero_tail(words, 3)?;
        let request = Self {
            creator_key: words[1],
            slot: words[2],
        };
        request.validate()?;
        Ok(request)
    }
}

/// Sixteen byte-address placements, packed as low/high page-index u32 halves in words 2..10.
/// Zero denotes an absent slot; present addresses are page aligned and below the user limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlOrdinaryPrepareLayoutRequest {
    pub creator_key: u64,
    pub bases: [u64; 16],
}

impl MemoryControlOrdinaryPrepareLayoutRequest {
    pub fn validate(self) -> Result<(), KernelStatus> {
        if self.creator_key == 0 || !self.bases.iter().any(|base| *base != 0) {
            return Err(invalid());
        }
        if self
            .bases
            .iter()
            .any(|base| *base != 0 && (*base >= ORDINARY_USER_LIMIT || *base % PAGE_BYTES != 0))
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub fn words(self) -> Result<[u64; MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS], KernelStatus> {
        self.validate()?;
        let mut words = [0; MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS];
        words[0] = MEMORY_CONTROL_ORDINARY_PREPARE_LAYOUT_ACTION;
        words[1] = self.creator_key;
        for pair in 0..8 {
            let low_page = self.bases[pair * 2] / PAGE_BYTES;
            let high_page = self.bases[pair * 2 + 1] / PAGE_BYTES;
            words[2 + pair] = low_page | (high_page << 32);
        }
        Ok(words)
    }

    pub fn from_words(words: &[u64]) -> Result<Self, KernelStatus> {
        require_action(words, 9)?;
        require_zero_tail(words, 10)?;
        let mut bases = [0; 16];
        for pair in 0..8 {
            bases[pair * 2] = (words[2 + pair] & 0xffff_ffff) * PAGE_BYTES;
            bases[pair * 2 + 1] = (words[2 + pair] >> 32) * PAGE_BYTES;
        }
        let request = Self {
            creator_key: words[1],
            bases,
        };
        request.validate()?;
        Ok(request)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlOrdinaryPreparePageRequest {
    pub creator_key: u64,
    pub slot: u64,
    pub page_index: u64,
}

impl MemoryControlOrdinaryPreparePageRequest {
    pub fn validate(self) -> Result<(), KernelStatus> {
        if self.creator_key == 0 || self.slot >= WINDOW_SLOT_COUNT {
            return Err(invalid());
        }
        Ok(())
    }

    pub fn words(self) -> Result<[u64; MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS], KernelStatus> {
        self.validate()?;
        let mut words = [0; MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS];
        words[0] = MEMORY_CONTROL_ORDINARY_PREPARE_PAGE_ACTION;
        words[1] = self.creator_key;
        words[2] = self.slot;
        words[3] = self.page_index;
        Ok(words)
    }

    pub fn from_words(words: &[u64]) -> Result<Self, KernelStatus> {
        require_action(words, 10)?;
        require_zero_tail(words, 4)?;
        let request = Self {
            creator_key: words[1],
            slot: words[2],
            page_index: words[3],
        };
        request.validate()?;
        Ok(request)
    }
}

/// MM's checked image projection. The kernel resolves `slot` through its original retained
/// backing and seals the resulting MappingId; no wire ObjectRef or mapping identity is accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlOrdinaryBulkWindow {
    pub profile_key: crate::kernel_abi::BulkBufferProfileKey,
    pub slot: u16,
    pub owner_member: u16,
    pub owner_offset: u64,
}

/// Final startup parameters are explicit scalar inputs; mapping hashes, layout generations and
/// pager authority are derived from the kernel's retained records and never accepted here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlOrdinarySealLayoutRequest {
    pub creator_key: u64,
    pub seal_generation: u64,
    pub startup_slot: u64,
    pub startup_offset: u32,
    pub startup_bytes: u32,
    pub environment_slot: Option<u64>,
    pub window_start: u64,
    pub window_end: u64,
    pub entropy_quality: u64,
    pub abi_revision: u64,
    pub bulk_windows: [Option<MemoryControlOrdinaryBulkWindow>; MAX_ORDINARY_INITIAL_BULK_WINDOWS],
}

impl MemoryControlOrdinarySealLayoutRequest {
    pub fn validate(self) -> Result<(), KernelStatus> {
        let environment_ok = self
            .environment_slot
            .map(|slot| slot < WINDOW_SLOT_COUNT && slot != self.startup_slot)
            .unwrap_or(true);
        let payload_end = u64::from(self.startup_offset) + u64::from(self.startup_bytes);
        if self.creator_key == 0
            || self.seal_generation == 0
            || self.startup_slot >= WINDOW_SLOT_COUNT
            || !environment_ok
            || self.startup_bytes == 0
            || payload_end > u64::from(u32::MAX)
            || self.window_start == 0
            || self.window_start % PAGE_BYTES != 0
            || self.window_end % PAGE_BYTES != 0
            || self.window_end <= self.window_start
            || self.window_end > ORDINARY_USER_LIMIT
            || self.entropy_quality > u64::from(u32::MAX)
            || self.abi_revision != u64::from(crate::startup_abi::STARTUP_ABI_REVISION)
        {
            return Err(invalid());
        }
        let mut previous_key = 0;
        let mut saw_none = false;
        for window in self.bulk_windows.into_iter() {
            let Some(window) = window else {
                saw_none = true;
                continue;
            };
            if saw_none
                || window.profile_key.raw() <= previous_key
                || u64::from(window.slot) >= WINDOW_SLOT_COUNT
                || u64::from(window.slot) == self.startup_slot
                || window.owner_member >= 16
                || window.owner_offset % PAGE_BYTES != 0
                || window.owner_offset.checked_add(PAGE_BYTES).is_none()
            {
                return Err(invalid());
            }
            previous_key = window.profile_key.raw();
        }
        Ok(())
    }

    pub fn words(self) -> Result<[u64; MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS], KernelStatus> {
        self.validate()?;
        let mut words = [0; MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS];
        words[0] = MEMORY_CONTROL_ORDINARY_SEAL_LAYOUT_ACTION;
        words[1] = self.creator_key;
        words[2] = self.seal_generation;
        words[3] = self.startup_slot + 1;
        words[4] = u64::from(self.startup_offset) | (u64::from(self.startup_bytes) << 32);
        words[5] = self.environment_slot.map_or(0, |slot| slot + 1);
        words[6] = self.window_start;
        words[7] = self.window_end;
        words[8] = self.entropy_quality;
        words[9] = self.abi_revision;
        for (index, window) in self.bulk_windows.into_iter().enumerate() {
            if let Some(window) = window {
                words[10 + index * 2] = window.profile_key.raw();
                words[11 + index * 2] = window.owner_offset
                    | (u64::from(window.slot) + 1)
                    | (u64::from(window.owner_member) << 5);
            }
        }
        Ok(words)
    }

    pub fn from_words(words: &[u64]) -> Result<Self, KernelStatus> {
        require_action(words, 11)?;
        require_zero_tail(words, 14)?;
        let mut bulk_windows = [None; MAX_ORDINARY_INITIAL_BULK_WINDOWS];
        for (index, window) in bulk_windows.iter_mut().enumerate() {
            let key = words[10 + index * 2];
            let packed = words[11 + index * 2];
            if key == 0 {
                if packed != 0 { return Err(invalid()); }
                continue;
            }
            let slot = packed & 0x1f;
            let owner_member = (packed >> 5) & 0x0f;
            if slot == 0 || packed & 0x0e00 != 0 {
                return Err(invalid());
            }
            *window = Some(MemoryControlOrdinaryBulkWindow {
                profile_key: crate::kernel_abi::BulkBufferProfileKey::new(key).ok_or_else(invalid)?,
                slot: (slot - 1) as u16,
                owner_member: owner_member as u16,
                owner_offset: packed & !0x0fff,
            });
        }
        if words[3] == 0 || words[3] > WINDOW_SLOT_COUNT || words[5] > WINDOW_SLOT_COUNT {
            return Err(invalid());
        }
        let request = Self {
            creator_key: words[1],
            seal_generation: words[2],
            startup_slot: words[3] - 1,
            startup_offset: words[4] as u32,
            startup_bytes: (words[4] >> 32) as u32,
            environment_slot: if words[5] == 0 {
                None
            } else {
                Some(words[5] - 1)
            },
            window_start: words[6],
            window_end: words[7],
            entropy_quality: words[8],
            abi_revision: words[9],
            bulk_windows,
        };
        request.validate()?;
        Ok(request)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryControlOrdinaryDescriptor {
    Selectors(MemoryControlOrdinaryRequest),
    Window(MemoryControlOrdinaryWindowRequest),
    Fill(MemoryControlOrdinaryFillRequest),
    SealOutput(MemoryControlOrdinarySealOutputRequest),
    PrepareLayout(MemoryControlOrdinaryPrepareLayoutRequest),
    PreparePage(MemoryControlOrdinaryPreparePageRequest),
    SealLayout(MemoryControlOrdinarySealLayoutRequest),
}

impl MemoryControlOrdinaryDescriptor {
    pub fn from_words(words: &[u64]) -> Result<Self, KernelStatus> {
        if words.len() != MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS {
            return Err(invalid());
        }
        match words[0] {
            1..=5 => MemoryControlOrdinaryRequest::from_words(words).map(Self::Selectors),
            MEMORY_CONTROL_ORDINARY_WINDOW_ACTION => {
                MemoryControlOrdinaryWindowRequest::from_words(words).map(Self::Window)
            }
            MEMORY_CONTROL_ORDINARY_FILL_ACTION => {
                MemoryControlOrdinaryFillRequest::from_words(words).map(Self::Fill)
            }
            MEMORY_CONTROL_ORDINARY_SEAL_OUTPUT_ACTION => {
                MemoryControlOrdinarySealOutputRequest::from_words(words).map(Self::SealOutput)
            }
            MEMORY_CONTROL_ORDINARY_PREPARE_LAYOUT_ACTION => {
                MemoryControlOrdinaryPrepareLayoutRequest::from_words(words)
                    .map(Self::PrepareLayout)
            }
            MEMORY_CONTROL_ORDINARY_PREPARE_PAGE_ACTION => {
                MemoryControlOrdinaryPreparePageRequest::from_words(words).map(Self::PreparePage)
            }
            MEMORY_CONTROL_ORDINARY_SEAL_LAYOUT_ACTION => {
                MemoryControlOrdinarySealLayoutRequest::from_words(words).map(Self::SealLayout)
            }
            _ => Err(invalid()),
        }
    }

    pub const fn creator_key(self) -> u64 {
        match self {
            Self::Selectors(request) => request.creator_key,
            Self::Window(request) => request.creator_key,
            Self::Fill(request) => request.creator_key,
            Self::SealOutput(request) => request.creator_key,
            Self::PrepareLayout(request) => request.creator_key,
            Self::PreparePage(request) => request.creator_key,
            Self::SealLayout(request) => request.creator_key,
        }
    }
}

#[repr(u64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryControlOrdinaryPhase {
    Reserved = 1,
    Building = 2,
    Unbound = 3,
    AwaitingScrub = 4,
    PhysicalClosed = 5,
    ConsumedNoCreator = 6,
    Transferred = 7,
}

impl MemoryControlOrdinaryPhase {
    pub const fn from_raw(value: u64) -> Option<Self> {
        match value {
            1 => Some(Self::Reserved),
            2 => Some(Self::Building),
            3 => Some(Self::Unbound),
            4 => Some(Self::AwaitingScrub),
            5 => Some(Self::PhysicalClosed),
            6 => Some(Self::ConsumedNoCreator),
            7 => Some(Self::Transferred),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlOrdinaryObservation {
    pub creator_key: u64,
    pub phase: MemoryControlOrdinaryPhase,
    pub address_space: Option<MemoryControlAddressSpaceIdentity>,
}

impl MemoryControlOrdinaryObservation {
    pub fn words(self) -> Result<[u64; 3], KernelStatus> {
        let absent = matches!(
            self.phase,
            MemoryControlOrdinaryPhase::Reserved | MemoryControlOrdinaryPhase::ConsumedNoCreator
        );
        if self.creator_key == 0 || absent != self.address_space.is_none() {
            return Err(invalid());
        }
        Ok([
            self.creator_key,
            self.phase as u64,
            self.address_space
                .map_or(0, |id| (id.generation() as u64) << 32 | id.slot() as u64),
        ])
    }

    pub fn from_result_words(words: [u64; 3]) -> Result<Self, KernelStatus> {
        let observation = Self {
            creator_key: words[0],
            phase: MemoryControlOrdinaryPhase::from_raw(words[1]).ok_or_else(invalid)?,
            address_space: if words[2] == 0 {
                None
            } else {
                Some(
                    MemoryControlAddressSpaceIdentity::new(
                        words[2] as u32,
                        (words[2] >> 32) as u32,
                    )
                    .ok_or_else(invalid)?,
                )
            },
        };
        observation.words()?;
        Ok(observation)
    }
}

fn invalid() -> KernelStatus {
    KernelStatus::InvalidDescriptor
}

fn checked_user_span(
    base: u64,
    pages: u64,
    guard_low_pages: u64,
    guard_high_pages: u64,
) -> Result<(), KernelStatus> {
    if base == 0 || base >= ORDINARY_USER_LIMIT {
        return Err(invalid());
    }
    let low = guard_low_pages
        .checked_mul(PAGE_BYTES)
        .ok_or_else(invalid)?;
    let payload = pages.checked_mul(PAGE_BYTES).ok_or_else(invalid)?;
    let high = guard_high_pages
        .checked_mul(PAGE_BYTES)
        .ok_or_else(invalid)?;
    let start = base.checked_sub(low).ok_or_else(invalid)?;
    let end = base
        .checked_add(payload)
        .and_then(|end| end.checked_add(high))
        .ok_or_else(invalid)?;
    if start == 0 || end > ORDINARY_USER_LIMIT || end <= base {
        return Err(invalid());
    }
    Ok(())
}

fn require_action(words: &[u64], action: u64) -> Result<(), KernelStatus> {
    if words.len() != MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS || words[0] != action {
        return Err(invalid());
    }
    Ok(())
}

fn require_zero_tail(words: &[u64], first_zero: usize) -> Result<(), KernelStatus> {
    if words[first_zero..].iter().any(|word| *word != 0) {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordinary_words(action: u64) -> [u64; MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS] {
        let mut words = [0; MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS];
        words[0] = action;
        words
    }

    #[test]
    fn legacy_stack_wire_is_not_an_ordinary_descriptor_action() {
        let legacy = MemoryControlOrdinaryStackRequest {
            creator_key: 17,
            base: 0x20_000,
            pages: 1,
            guard_low_pages: 1,
            guard_high_pages: 1,
        };
        assert_eq!(
            MemoryControlOrdinaryStackRequest::from_words(&legacy.words()),
            Ok(legacy)
        );
        assert!(MemoryControlOrdinaryDescriptor::from_words(&legacy.words()).is_err());
        let mut new_window_action = ordinary_words(6);
        new_window_action[1] = 17;
        new_window_action[2] = 0;
        new_window_action[3] = 5;
        new_window_action[4] = legacy.base;
        new_window_action[5] = legacy.pages;
        new_window_action[6] = legacy.guard_low_pages;
        new_window_action[7] = legacy.guard_high_pages;
        assert!(MemoryControlOrdinaryDescriptor::from_words(&new_window_action).is_ok());
    }

    #[test]
    fn ordinary_selectors_keep_semantics_with_fifteen_canonical_words() {
        let query = MemoryControlOrdinaryRequest {
            action: MemoryControlOrdinaryAction::Query,
            reply: RawHandle::INVALID,
            creator_key: 17,
            launch: 0,
            caller_local_la: RawHandle::INVALID,
            assembly_revision: 0,
            package_instance: 0,
        };
        let words = query.words();
        assert_eq!(words.len(), 15);
        assert_eq!(MemoryControlOrdinaryRequest::from_words(&words), Ok(query));
        assert_eq!(
            MemoryControlOrdinaryDescriptor::from_words(&words),
            Ok(MemoryControlOrdinaryDescriptor::Selectors(query))
        );
        assert!(MemoryControlOrdinaryRequest::from_words(&words[..8]).is_err());
        for index in 7..15 {
            let mut changed = words;
            changed[index] = 1;
            assert!(MemoryControlOrdinaryDescriptor::from_words(&changed).is_err());
        }
    }

    #[test]
    fn window_kinds_enforce_hash_guard_and_complete_user_span_contracts() {
        let output = MemoryControlOrdinaryWindowRequest {
            creator_key: 17,
            slot: 2,
            kind: MemoryControlOrdinaryWindowKind::OutputRO,
            base: 0,
            pages: 2,
            guard_low_pages: 0,
            guard_high_pages: 0,
            hash: [1, 0, 0, 0],
            security_class: MemorySecurityClass::Ordinary,
        };
        let words = output.words().unwrap();
        assert_eq!(words.len(), 15);
        assert_eq!(
            MemoryControlOrdinaryWindowRequest::from_words(&words),
            Ok(output)
        );
        assert_eq!(
            MemoryControlOrdinaryDescriptor::from_words(&words),
            Ok(MemoryControlOrdinaryDescriptor::Window(output))
        );
        let stack = MemoryControlOrdinaryWindowRequest {
            kind: MemoryControlOrdinaryWindowKind::Stack,
            base: 0x20_000,
            pages: 1,
            guard_low_pages: 1,
            guard_high_pages: 1,
            hash: [0; 4],
            ..output
        };
        assert_eq!(
            MemoryControlOrdinaryWindowRequest::from_words(&stack.words().unwrap()),
            Ok(stack)
        );
        let secret = MemoryControlOrdinaryWindowRequest {
            kind: MemoryControlOrdinaryWindowKind::PrivateImage,
            base: 0x30_000,
            hash: [0; 4],
            security_class: MemorySecurityClass::SystemSecret,
            ..output
        };
        let secret_words = secret.words().unwrap();
        assert_eq!(secret_words[12], u64::from(MemorySecurityClass::SystemSecret.raw()));
        assert_eq!(MemoryControlOrdinaryWindowRequest::from_words(&secret_words), Ok(secret));
        let mut unknown_class = secret_words;
        unknown_class[12] = 2;
        assert!(MemoryControlOrdinaryWindowRequest::from_words(&unknown_class).is_err());
        assert!(MemoryControlOrdinaryWindowRequest {
            security_class: MemorySecurityClass::SystemSecret,
            ..output
        }
        .words()
        .is_err());
        for bad in [
            MemoryControlOrdinaryWindowRequest { slot: 16, ..output },
            MemoryControlOrdinaryWindowRequest {
                creator_key: 0,
                ..output
            },
            MemoryControlOrdinaryWindowRequest {
                hash: [0; 4],
                ..output
            },
            MemoryControlOrdinaryWindowRequest {
                base: PAGE_BYTES,
                ..output
            },
            MemoryControlOrdinaryWindowRequest {
                kind: MemoryControlOrdinaryWindowKind::PrivateImage,
                base: ORDINARY_USER_LIMIT - PAGE_BYTES,
                pages: 2,
                hash: [0; 4],
                ..output
            },
            MemoryControlOrdinaryWindowRequest {
                base: 0x1000,
                guard_low_pages: 1,
                kind: MemoryControlOrdinaryWindowKind::Stack,
                hash: [0; 4],
                ..output
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
        for index in 12..15 {
            let mut changed = words;
            changed[index] = 1;
            assert!(MemoryControlOrdinaryDescriptor::from_words(&changed).is_err());
        }
    }

    #[test]
    fn fill_zero_or_user_staging_ranges_are_canonical_and_bounded() {
        let zero = MemoryControlOrdinaryFillRequest {
            creator_key: 17,
            slot: 3,
            page_index: 9,
            staging_va: 0,
            bytes: 0,
        };
        let zero_words = zero.words().unwrap();
        assert_eq!(
            MemoryControlOrdinaryFillRequest::from_words(&zero_words),
            Ok(zero)
        );
        assert_eq!(
            MemoryControlOrdinaryDescriptor::from_words(&zero_words),
            Ok(MemoryControlOrdinaryDescriptor::Fill(zero))
        );
        let fill = MemoryControlOrdinaryFillRequest {
            staging_va: ORDINARY_USER_LIMIT - 4096,
            bytes: 4096,
            ..zero
        };
        assert_eq!(
            MemoryControlOrdinaryFillRequest::from_words(&fill.words().unwrap()),
            Ok(fill)
        );
        for bad in [
            MemoryControlOrdinaryFillRequest {
                creator_key: 0,
                ..fill
            },
            MemoryControlOrdinaryFillRequest { slot: 16, ..fill },
            MemoryControlOrdinaryFillRequest {
                staging_va: 0,
                ..fill
            },
            MemoryControlOrdinaryFillRequest { bytes: 0, ..fill },
            MemoryControlOrdinaryFillRequest {
                bytes: 4097,
                ..fill
            },
            MemoryControlOrdinaryFillRequest {
                staging_va: ORDINARY_USER_LIMIT - 1,
                bytes: 2,
                ..fill
            },
            MemoryControlOrdinaryFillRequest {
                staging_va: u64::MAX - 1,
                bytes: 4,
                ..fill
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn output_and_prepared_page_actions_reject_wrong_action_or_nonzero_reserved_words() {
        let output = MemoryControlOrdinarySealOutputRequest {
            creator_key: 17,
            slot: 15,
        };
        let output_words = output.words().unwrap();
        assert_eq!(
            MemoryControlOrdinarySealOutputRequest::from_words(&output_words),
            Ok(output)
        );
        let page = MemoryControlOrdinaryPreparePageRequest {
            creator_key: 17,
            slot: 1,
            page_index: 7,
        };
        let page_words = page.words().unwrap();
        assert_eq!(
            MemoryControlOrdinaryPreparePageRequest::from_words(&page_words),
            Ok(page)
        );
        for (mut words, index) in [(output_words, 3), (page_words, 4)] {
            words[index] = 1;
            assert!(MemoryControlOrdinaryDescriptor::from_words(&words).is_err());
        }
    }

    #[test]
    fn prepare_layout_packs_all_slots_and_rejects_noncanonical_placement_words() {
        let mut bases = [0; 16];
        bases[0] = PAGE_BYTES;
        bases[1] = ((1u64 << 26) - 1) * PAGE_BYTES;
        bases[15] = 41 * PAGE_BYTES;
        let request = MemoryControlOrdinaryPrepareLayoutRequest {
            creator_key: 17,
            bases,
        };
        let words = request.words().unwrap();
        assert_eq!(words.len(), 15);
        assert_eq!(
            MemoryControlOrdinaryPrepareLayoutRequest::from_words(&words),
            Ok(request)
        );
        assert_eq!(words[2], 1 | (((1u64 << 26) - 1) << 32));
        assert_eq!(words[9], 41u64 << 32);
        assert_eq!(
            MemoryControlOrdinaryDescriptor::from_words(&words),
            Ok(MemoryControlOrdinaryDescriptor::PrepareLayout(request))
        );
        for bad in [
            MemoryControlOrdinaryPrepareLayoutRequest {
                creator_key: 0,
                ..request
            },
            MemoryControlOrdinaryPrepareLayoutRequest {
                bases: [0; 16],
                ..request
            },
            MemoryControlOrdinaryPrepareLayoutRequest {
                bases: {
                    let mut x = [0; 16];
                    x[0] = 1;
                    x
                },
                ..request
            },
            MemoryControlOrdinaryPrepareLayoutRequest {
                bases: {
                    let mut x = [0; 16];
                    x[0] = ORDINARY_USER_LIMIT;
                    x
                },
                ..request
            },
        ] {
            assert!(bad.validate().is_err());
            assert!(bad.words().is_err());
        }
        let mut reserved = words;
        reserved[10] = 1;
        assert!(MemoryControlOrdinaryDescriptor::from_words(&reserved).is_err());
        let mut high_half = words;
        high_half[2] |= 1 << 63;
        assert!(MemoryControlOrdinaryDescriptor::from_words(&high_half).is_err());
    }

    #[test]
    fn seal_layout_retains_two_canonical_bulk_backing_projections() {
        let request = MemoryControlOrdinarySealLayoutRequest {
            creator_key: 17, seal_generation: 8, startup_slot: 0,
            startup_offset: 128, startup_bytes: 512, environment_slot: None,
            window_start: 0x1000, window_end: 0x40000, entropy_quality: 3,
            abi_revision: u64::from(crate::startup_abi::STARTUP_ABI_REVISION),
            bulk_windows: [
                Some(MemoryControlOrdinaryBulkWindow {
                    profile_key: crate::kernel_abi::BulkBufferProfileKey::new(1).unwrap(),
                    slot: 4, owner_member: 0, owner_offset: 0x22000,
                }),
                Some(MemoryControlOrdinaryBulkWindow {
                    profile_key: crate::kernel_abi::BulkBufferProfileKey::new(2).unwrap(),
                    slot: 5, owner_member: 1, owner_offset: 0x33000,
                }),
            ],
        };
        let words = request.words().unwrap();
        assert_eq!(words[10..], [1, 0x22005, 2, 0x33026, 0]);
        assert_eq!(MemoryControlOrdinarySealLayoutRequest::from_words(&words), Ok(request));
        let mut absent = words;
        absent[10] = 0;
        assert!(MemoryControlOrdinarySealLayoutRequest::from_words(&absent).is_err());
        let mut bad_slot = words;
        bad_slot[11] = (words[11] & !0x1f) | 17;
        assert!(MemoryControlOrdinarySealLayoutRequest::from_words(&bad_slot).is_err());
        let mut reserved = words;
        reserved[11] |= 1 << 9;
        assert!(MemoryControlOrdinarySealLayoutRequest::from_words(&reserved).is_err());
        let mut noncanonical = words;
        noncanonical[12] = 1;
        assert!(MemoryControlOrdinarySealLayoutRequest::from_words(&noncanonical).is_err());
    }

    #[test]
    fn seal_layout_packs_required_startup_and_optional_distinct_environment() {
        let request = MemoryControlOrdinarySealLayoutRequest {
            creator_key: 17,
            seal_generation: 8,
            startup_slot: 0,
            startup_offset: 128,
            startup_bytes: 512,
            environment_slot: Some(1),
            window_start: 0x1000,
            window_end: 0x9000,
            entropy_quality: 3,
            abi_revision: u64::from(crate::startup_abi::STARTUP_ABI_REVISION),
            bulk_windows: [None; MAX_ORDINARY_INITIAL_BULK_WINDOWS],
        };
        let words = request.words().unwrap();
        assert_eq!(words.len(), 15);
        assert_eq!(words[3], 1);
        assert_eq!(words[4], 128 | (512 << 32));
        assert_eq!(words[5], 2);
        assert_eq!(
            MemoryControlOrdinarySealLayoutRequest::from_words(&words),
            Ok(request)
        );
        assert_eq!(
            MemoryControlOrdinaryDescriptor::from_words(&words),
            Ok(MemoryControlOrdinaryDescriptor::SealLayout(request))
        );
        for bad in [
            MemoryControlOrdinarySealLayoutRequest {
                seal_generation: 0,
                ..request
            },
            MemoryControlOrdinarySealLayoutRequest {
                startup_slot: 16,
                ..request
            },
            MemoryControlOrdinarySealLayoutRequest {
                environment_slot: Some(0),
                ..request
            },
            MemoryControlOrdinarySealLayoutRequest {
                startup_bytes: 0,
                ..request
            },
            MemoryControlOrdinarySealLayoutRequest {
                startup_offset: u32::MAX,
                startup_bytes: 1,
                ..request
            },
            MemoryControlOrdinarySealLayoutRequest {
                window_start: 0,
                ..request
            },
            MemoryControlOrdinarySealLayoutRequest {
                window_end: ORDINARY_USER_LIMIT + PAGE_BYTES,
                ..request
            },
            MemoryControlOrdinarySealLayoutRequest {
                entropy_quality: u64::from(u32::MAX) + 1,
                ..request
            },
            MemoryControlOrdinarySealLayoutRequest {
                abi_revision: 0,
                ..request
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
        let mut reserved = words;
        reserved[10] = 1;
        assert!(MemoryControlOrdinaryDescriptor::from_words(&reserved).is_err());
        let mut invalid_slot = words;
        invalid_slot[3] = 0;
        assert!(MemoryControlOrdinaryDescriptor::from_words(&invalid_slot).is_err());
    }

    #[test]
    fn selectors_and_physical_results_never_alias_absence() {
        let query = MemoryControlOrdinaryRequest {
            action: MemoryControlOrdinaryAction::Query,
            reply: RawHandle::INVALID,
            creator_key: 17,
            launch: 0,
            caller_local_la: RawHandle::INVALID,
            assembly_revision: 0,
            package_instance: 0,
        };
        let mut words = query.words();
        words[2] = 0;
        assert!(MemoryControlOrdinaryRequest::from_words(&words).is_err());
        assert_eq!(
            MemoryControlOrdinaryObservation::from_result_words([17, 6, 0])
                .unwrap()
                .words(),
            Ok([17, 6, 0])
        );
        for words in [[0, 6, 0], [17, 2, 0], [17, 6, 1 << 32], [17, 5, 7]] {
            assert!(MemoryControlOrdinaryObservation::from_result_words(words).is_err());
        }
    }
}
