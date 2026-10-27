//! ScriptOS Native kernel ABI revision 35 的线级契约。
//!
//! 本模块只描述“位如何解释”，不放进程、调度、授权或 provider 策略。所有
//! 来自非可信调用方的整数都必须先经过本模块定义的解码和保留位校验，不能
//! 直接转成 Rust `enum`。完整寄存器语义见 `docs/interfaces/kernel-abi/native-abi-v25.1.md`。

use core::mem::{align_of, size_of};

use crate::byte_stream::{BYTE_SINK_OPERATION_WRITE, BYTE_SOURCE_OPERATION_READ};

/// ScriptOS Native kernel ABI 的精确修订号。
///
/// `StartCommit` 必须要求调用方和系统支持完全相同的值；不存在向后兼容范围。
pub const KERNEL_ABI_REVISION: u32 = 35;

/// StartCommit success payload tag. Epoch and commit sequence are both nonzero.
pub const START_COMMIT_OUTCOME_STARTED: u64 = 1;
/// Authenticated BootServiceSet target termination; epoch is nonzero and status is canonical,
/// non-success. This observation carries no launch, completion, or refund authority.
pub const START_COMMIT_OUTCOME_TARGET_FAILED: u64 = 2;

/// Native ELF manifest 中声明的 trap ABI class。
#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrapAbiClass {
    ScriptOsNative = 1,
}

impl TrapAbiClass {
    pub const fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::ScriptOsNative),
            _ => None,
        }
    }
}

/// Native ELF manifest 中标识 ScriptOS trap ABI 的值。
pub const SCRIPTOS_NATIVE_TRAP_ABI: u16 = TrapAbiClass::ScriptOsNative as u16;

/// StartPrepare/RootImagePlan 固定的初始 CPU execution class。
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionClass {
    None = 0,
    NativeRv64Integer = 1,
}

impl ExecutionClass {
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::None),
            1 => Some(Self::NativeRv64Integer),
            _ => None,
        }
    }
}

/// `ecall` 输入寄存器 `a7` 中的唯一合法调用类。
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelCall {
    CapInvoke = 0,
    WaitControl = 1,
    CurrentExecution = 2,
}

impl KernelCall {
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::CapInvoke),
            1 => Some(Self::WaitControl),
            2 => Some(Self::CurrentExecution),
            _ => None,
        }
    }
}

/// 内核调用的传输层状态。provider 业务错误必须留在 provider 回复中。
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelStatus {
    Success = 0,
    UnknownKernelCall = 1,
    InvalidHandle = 2,
    StaleHandle = 3,
    WrongHandleType = 4,
    UnsupportedOperation = 5,
    AbiRevisionMismatch = 6,
    OperationDenied = 7,
    DeadlineExceeded = 8,
    Cancelled = 9,
    WouldBlock = 10,
    InvalidDescriptor = 11,
    InvalidUserBuffer = 12,
    HandleTableFull = 13,
    ResourceExhausted = 14,
    ProcessExiting = 15,
    ProviderDead = 16,
    StalePermit = 17,
    AlreadyCompleted = 18,
    ClockEpochMismatch = 19,
    AuditUnavailable = 20,
    ReentrantCall = 21,
    /// Typed object exists but its authority state has not reached the operation's required phase.
    WrongState = 22,
}

impl KernelStatus {
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::Success),
            1 => Some(Self::UnknownKernelCall),
            2 => Some(Self::InvalidHandle),
            3 => Some(Self::StaleHandle),
            4 => Some(Self::WrongHandleType),
            5 => Some(Self::UnsupportedOperation),
            6 => Some(Self::AbiRevisionMismatch),
            7 => Some(Self::OperationDenied),
            8 => Some(Self::DeadlineExceeded),
            9 => Some(Self::Cancelled),
            10 => Some(Self::WouldBlock),
            11 => Some(Self::InvalidDescriptor),
            12 => Some(Self::InvalidUserBuffer),
            13 => Some(Self::HandleTableFull),
            14 => Some(Self::ResourceExhausted),
            15 => Some(Self::ProcessExiting),
            16 => Some(Self::ProviderDead),
            17 => Some(Self::StalePermit),
            18 => Some(Self::AlreadyCompleted),
            19 => Some(Self::ClockEpochMismatch),
            20 => Some(Self::AuditUnavailable),
            21 => Some(Self::ReentrantCall),
            22 => Some(Self::WrongState),
            _ => None,
        }
    }
}

/// 64-bit handle 中携带的对象类型标签。
///
/// 标签只用于快速拒绝明显的错型调用；对象身份仍由所属进程的 handle table
/// 中 `(slot, generation)` 的活跃记录决定。
#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandleType {
    Endpoint = 1,
    Reply = 2,
    Invocation = 3,
    Process = 4,
    Thread = 5,
    Buffer = 6,
    SharedRegion = 7,
    Clock = 8,
    /// 一次线性启动许可（D113）。只能作为 exact-generation Move attachment
    /// 转交唯一所有权；Restrict/Duplicate/Delegate/Borrow 一律拒绝。
    StartPermit = 9,
    HiveBaseGateway = 10,
    ByteSource = 11,
    ByteSink = 12,
    Namespace = 13,
    Directory = 14,
    File = 15,
    /// 密封/绑定的地址空间（D113 StartPrepare 的唯一 Move attachment）。
    AddressSpace = 16,
    /// 长期 scoped 启动权威（D113 StartPrepare 的 target type）。
    LaunchAuthority = 17,
    /// Workspace Environment Service 签发的 immutable environment view（D116）。
    EnvView = 18,
    /// exact driver-local device lease projection（D72/DEV-1）。
    Device = 19,
    /// exact SYSTEM MM 的 root-pinned runtime kernel-control capability（D127）。
    /// v2只授权device virtual-layout projection与machine-approved pinned DMA publication；
    /// 普通map/protect/page-in不因持有该handle自动获得授权。
    MemoryControl = 20,
    /// Immutable whole-object cache reference. Generic Close consumes one reference;
    /// physical cache/backing retirement belongs to the original Source owner.
    Source = 21,
    /// Provider-owned object reference; no payload or independent IPC route.
    ServiceReference = 22,
    /// MM Ready 联合提交前，把 boot materializer 的唯一 registry/accounting
    /// 所有权线性移交给 exact SYSTEM MM。只允许 kernel-private boot producer
    /// 铸造，不存在普通创建、复制、委托或 Borrow 路径。
    ///
    /// 23..=31 为后续通用核心对象保留；34..=63 为后续启动期/系统线性
    /// authority 保留。保留 tag 必须继续 decode 为 unknown，不能产生占位对象。
    BootMemoryHandoff = 32,
    /// Generation-scoped kernel audit terminal stream. Only the canonical Audit root receives
    /// this non-transferable observation.
    AuditStream = 33,
}

impl HandleType {
    pub const fn from_tag(tag: u16) -> Option<Self> {
        match tag {
            1 => Some(Self::Endpoint),
            2 => Some(Self::Reply),
            3 => Some(Self::Invocation),
            4 => Some(Self::Process),
            5 => Some(Self::Thread),
            6 => Some(Self::Buffer),
            7 => Some(Self::SharedRegion),
            8 => Some(Self::Clock),
            9 => Some(Self::StartPermit),
            10 => Some(Self::HiveBaseGateway),
            11 => Some(Self::ByteSource),
            12 => Some(Self::ByteSink),
            13 => Some(Self::Namespace),
            14 => Some(Self::Directory),
            15 => Some(Self::File),
            16 => Some(Self::AddressSpace),
            17 => Some(Self::LaunchAuthority),
            18 => Some(Self::EnvView),
            19 => Some(Self::Device),
            20 => Some(Self::MemoryControl),
            21 => Some(Self::Source),
            22 => Some(Self::ServiceReference),
            32 => Some(Self::BootMemoryHandoff),
            33 => Some(Self::AuditStream),
            _ => None,
        }
    }
}

pub const AUDIT_STREAM_INTERFACE_ID: [u64; 2] = [0x534f_5341_5544_4954, 0x0000_0000_0000_0001];
pub const AUDIT_STREAM_INTERFACE_REVISION: u32 = 3;
pub const AUDIT_STREAM_OPERATION_SET_ID: u64 = 0x534f_5341_5544_0003;
pub const AUDIT_STREAM_OPERATION_DRAIN: OperationId = OperationId(1);
pub const AUDIT_STREAM_OPERATION_READ_PROGRESS: OperationId = OperationId(2);
pub const AUDIT_STREAM_OPERATION_SEAL_PREFIX: OperationId = OperationId(3);
pub const AUDIT_STREAM_OPERATION_ACKNOWLEDGE_PREFIX: OperationId = OperationId(4);
/// Observe the original boot request cut and current exact acknowledged cursor.
pub const AUDIT_STREAM_OPERATION_READ_BOOT_CHECKPOINT: OperationId = OperationId(5);
pub const AUDIT_STREAM_RIGHT_DRAIN: u64 = 1 << 0;
pub const AUDIT_STREAM_RIGHT_WAIT: u64 = 1 << 1;
pub const AUDIT_STREAM_KNOWN_RIGHTS: u64 = AUDIT_STREAM_RIGHT_DRAIN | AUDIT_STREAM_RIGHT_WAIT;
pub const AUDIT_STREAM_READABLE: u32 = 1 << 0;
pub const AUDIT_STREAM_RECORD_BYTES: u64 =
    crate::audit_record::INVOCATION_AUDIT_RECORD_BYTES as u64;

/// 调用方可见的非伪造对象引用。
///
/// ```text
/// 63                 48 47                 24 23                  0
/// +--------------------+----------------------+--------------------+
/// | type tag (16 bits) | generation (24 bits) | slot (24 bits)     |
/// +--------------------+----------------------+--------------------+
/// ```
///
/// `0` 永远无效，generation `0` 永远不分配。generation 用尽的槽必须退役，
/// 不允许回绕后重新暴露旧 handle。
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RawHandle(u64);

impl RawHandle {
    pub const INVALID: Self = Self(0);
    pub const SLOT_BITS: u32 = 24;
    pub const GENERATION_BITS: u32 = 24;
    pub const TYPE_BITS: u32 = 16;
    pub const SLOT_MASK: u64 = (1u64 << Self::SLOT_BITS) - 1;
    pub const GENERATION_MASK: u64 = (1u64 << Self::GENERATION_BITS) - 1;

    pub const fn new(slot: u32, generation: u32, kind: HandleType) -> Option<Self> {
        if slot as u64 > Self::SLOT_MASK
            || generation == 0
            || generation as u64 > Self::GENERATION_MASK
        {
            return None;
        }
        Some(Self(
            slot as u64
                | ((generation as u64) << Self::SLOT_BITS)
                | ((kind as u64) << (Self::SLOT_BITS + Self::GENERATION_BITS)),
        ))
    }

    /// 只包装来自寄存器或描述符的位；使用前仍必须调用 [`Self::decode`]。
    pub const fn from_raw_unchecked(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }

    pub const fn decode(self) -> Option<HandleParts> {
        let generation = ((self.0 >> Self::SLOT_BITS) & Self::GENERATION_MASK) as u32;
        let tag = (self.0 >> (Self::SLOT_BITS + Self::GENERATION_BITS)) as u16;
        if generation == 0 {
            return None;
        }
        match HandleType::from_tag(tag) {
            Some(kind) => Some(HandleParts {
                slot: (self.0 & Self::SLOT_MASK) as u32,
                generation,
                kind,
            }),
            None => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandleParts {
    pub slot: u32,
    pub generation: u32,
    pub kind: HandleType,
}

/// provider operation 的稳定编号。编号空间由 handle type 对应的 provider 拥有。
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperationId(pub u32);

/// 所有 handle type 共同保留的内核 meta operation 空间。
/// provider/interface operation 不得占用 `0xffff_ff00..=0xffff_ffff`。
pub const META_OPERATION_CLOSE: OperationId = OperationId(0xffff_ff00);
pub const META_OPERATION_RESTRICT: OperationId = OperationId(0xffff_ff01);
pub const META_OPERATION_DUPLICATE: OperationId = OperationId(0xffff_ff02);

/// LaunchAuthority / StartPermit are kernel-intrinsic interfaces. Their operation numbers are
/// part of the Native ABI and therefore live in the shared wire schema rather than in a
/// kernel implementation module.
pub const LAUNCH_AUTHORITY_OPERATION_START_PREPARE: OperationId = OperationId(1);
/// Narrow a machine-approved SYSTEM issuer into one exact ordinary SYSTEM authority.
pub const LAUNCH_AUTHORITY_OPERATION_NARROW_SYSTEM: OperationId = OperationId(2);
pub const LAUNCH_AUTHORITY_RIGHT_NARROW_SYSTEM: u64 = 1;

/// The issuer supplies workspace, exact ABI and execution class. These six words only narrow
/// its target names, deadline and per-child ceilings; they never approve a target. A zero
/// `(ticks, clock_epoch)` pair asks the kernel to inherit the issuer's exact held deadline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemLaunchNarrowDescriptor {
    pub assembly_revision: u64,
    pub package_instance: u64,
    pub deadline: AbsoluteDeadline,
    pub draft_ceiling: u32,
    pub staged_ceiling: u32,
}

impl SystemLaunchNarrowDescriptor {
    pub fn from_words(words: &[u64]) -> Result<Self, KernelStatus> {
        if words.len() != 6
            || words[0] == 0
            || words[1] == 0
            || words[3] > u32::MAX as u64
            || words[4] == 0
            || words[4] > u32::MAX as u64
            || words[5] > u32::MAX as u64
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let deadline = AbsoluteDeadline::new(words[2], words[3] as u32);
        let inherit_deadline = words[2] == 0 && words[3] == 0;
        if !inherit_deadline
            && (words[2] == 0 || words[3] == 0 || !deadline.is_well_formed())
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(Self {
            assembly_revision: words[0],
            package_instance: words[1],
            deadline,
            draft_ceiling: words[4] as u32,
            staged_ceiling: words[5] as u32,
        })
    }

    pub const fn words(self) -> [u64; 6] {
        [
            self.assembly_revision,
            self.package_instance,
            self.deadline.ticks,
            self.deadline.clock_epoch as u64,
            self.draft_ceiling as u64,
            self.staged_ceiling as u64,
        ]
    }

    /// Canonical immutable Buffer body: one current header, six words, no context or attachments.
    pub fn encode_buffer_descriptor(self) -> Result<[u8; 80], KernelStatus> {
        Self::from_words(&self.words())?;
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: 0,
            word_count: 6,
            attachment_count: 0,
            words_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
            attachments_offset: 0,
            total_bytes: 80,
            context_handle_low: 0,
            context_handle_high: 0,
        };
        let mut bytes = [0; 80];
        bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
        for (chunk, word) in bytes[InvocationDescriptorHeader::BYTE_LEN..]
            .chunks_exact_mut(8)
            .zip(self.words())
        {
            chunk.copy_from_slice(&word.to_le_bytes());
        }
        Ok(bytes)
    }
}
pub const START_PERMIT_OPERATION_STAGE_HANDLES: OperationId = OperationId(1);
pub const START_PERMIT_OPERATION_COMMIT: OperationId = OperationId(2);
/// Stage the exact Prepared target Process's ProcessSelf observation grant through an immutable Buffer descriptor.
pub const START_PERMIT_OPERATION_STAGE_PROCESS_SELF: OperationId = OperationId(3);
/// The exact trusted PM may acquire its target coordinator before Commit/Close.
pub const START_PERMIT_OPERATION_ACQUIRE_TARGET_PROCESS: OperationId = OperationId(4);
/// Canonical SYSTEM Assembler creates one exact Namespace from its original Prepared permit.
pub const START_PERMIT_OPERATION_CREATE_NAMESPACE: OperationId = OperationId(5);
/// Create one ordinary Endpoint from the original Prepared StartPermit transaction.
pub const START_PERMIT_OPERATION_CREATE_ENDPOINT: OperationId = OperationId(6);

/// `BootMemoryHandoff` v1 唯一的只读 bootstrap transport operation。成功结果是 kernel
/// 在 exact MM AddressSpace 中安装的 sealed `RO+NX` temporary window 的 GVA、exact bytes
/// 与 schema revision；它不是 Buffer、MemoryObject 或可转移 authority。
pub const BOOT_MEMORY_HANDOFF_OPERATION_IMPORT_WINDOW_DESCRIBE: OperationId = OperationId(1);

/// D127 MemoryControl v3. This root-pinned authority is distinct from the one-shot
/// BootMemoryHandoff. It owns both device virtual-layout projection and the trusted publication
/// of machine-approved pinned DMA and ordinary bulk Buffer windows.
pub const C3_MEMORY_CONTROL_INTERFACE_ID: [u64; 2] = [0x534f_534d_454d_4354, 3];
pub const C3_MEMORY_CONTROL_INTERFACE_REVISION: u32 = 3;
pub const C3_MEMORY_CONTROL_OPERATION_SET_ID: u64 = 0x534f_534d_4354_0003;
pub const C3_MEMORY_CONTROL_KNOWN_RIGHTS: u64 = 0x3f;
pub const C3_MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS: usize = 6;
pub const C4_MEMORY_CONTROL_INTERFACE_ID: [u64; 2] = [0x534f_534d_454d_4354, 4];
pub const C4_MEMORY_CONTROL_INTERFACE_REVISION: u32 = 8;
pub const C4_MEMORY_CONTROL_OPERATION_SET_ID: u64 = 0x534f_534d_4354_0008;
pub const C4_MEMORY_CONTROL_KNOWN_RIGHTS: u64 = 0x1ff;
pub const C4_MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS: usize = 15;
#[cfg(feature = "c4-memory-import")]
pub const MEMORY_CONTROL_INTERFACE_ID: [u64; 2] = C4_MEMORY_CONTROL_INTERFACE_ID;
#[cfg(not(feature = "c4-memory-import"))]
pub const MEMORY_CONTROL_INTERFACE_ID: [u64; 2] = C3_MEMORY_CONTROL_INTERFACE_ID;
#[cfg(feature = "c4-memory-import")]
pub const MEMORY_CONTROL_INTERFACE_REVISION: u32 = C4_MEMORY_CONTROL_INTERFACE_REVISION;
#[cfg(not(feature = "c4-memory-import"))]
pub const MEMORY_CONTROL_INTERFACE_REVISION: u32 = C3_MEMORY_CONTROL_INTERFACE_REVISION;
#[cfg(feature = "c4-memory-import")]
pub const MEMORY_CONTROL_OPERATION_SET_ID: u64 = C4_MEMORY_CONTROL_OPERATION_SET_ID;
#[cfg(not(feature = "c4-memory-import"))]
pub const MEMORY_CONTROL_OPERATION_SET_ID: u64 = C3_MEMORY_CONTROL_OPERATION_SET_ID;
pub const MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT: OperationId = OperationId(1);
pub const MEMORY_CONTROL_OPERATION_CANCEL_DEVICE_LAYOUT: OperationId = OperationId(2);
pub const MEMORY_CONTROL_OPERATION_OBSERVE_DEVICE_LAYOUT: OperationId = OperationId(3);
pub const MEMORY_CONTROL_OPERATION_ACKNOWLEDGE_DEVICE_LAYOUT_RELEASE: OperationId = OperationId(4);
pub const MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW: OperationId = OperationId(5);
pub const MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW: OperationId = OperationId(6);
pub const MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS: OperationId = OperationId(7);
pub const MEMORY_CONTROL_OPERATION_SOURCE_FACTORY: OperationId = OperationId(8);
pub const MEMORY_CONTROL_RIGHT_SOURCE_FACTORY: u64 = 1 << 7;
pub const MEMORY_CONTROL_OPERATION_ORDINARY_CREATOR: OperationId = OperationId(9);
pub const MEMORY_CONTROL_RIGHT_ORDINARY_CREATOR: u64 = 1 << 8;
pub const MEMORY_CONTROL_RIGHT_TRANSACT_ANONYMOUS: u64 = 1 << 6;
pub const MEMORY_CONTROL_RIGHT_PROJECT_DEVICE_LAYOUT: u64 = 1 << 0;
pub const MEMORY_CONTROL_RIGHT_CANCEL_DEVICE_LAYOUT: u64 = 1 << 1;
pub const MEMORY_CONTROL_RIGHT_OBSERVE_DEVICE_LAYOUT: u64 = 1 << 2;
pub const MEMORY_CONTROL_RIGHT_ACKNOWLEDGE_DEVICE_LAYOUT_RELEASE: u64 = 1 << 3;
pub const MEMORY_CONTROL_RIGHT_PUBLISH_PINNED_DMA_WINDOW: u64 = 1 << 4;
pub const MEMORY_CONTROL_RIGHT_PUBLISH_BULK_BUFFER_WINDOW: u64 = 1 << 5;
pub const MEMORY_CONTROL_KNOWN_RIGHTS: u64 = MEMORY_CONTROL_RIGHT_PROJECT_DEVICE_LAYOUT
    | MEMORY_CONTROL_RIGHT_CANCEL_DEVICE_LAYOUT
    | MEMORY_CONTROL_RIGHT_OBSERVE_DEVICE_LAYOUT
    | MEMORY_CONTROL_RIGHT_ACKNOWLEDGE_DEVICE_LAYOUT_RELEASE
    | MEMORY_CONTROL_RIGHT_PUBLISH_PINNED_DMA_WINDOW
    | MEMORY_CONTROL_RIGHT_PUBLISH_BULK_BUFFER_WINDOW
    | if cfg!(feature = "c4-memory-import") {
        MEMORY_CONTROL_RIGHT_TRANSACT_ANONYMOUS | MEMORY_CONTROL_RIGHT_SOURCE_FACTORY | MEMORY_CONTROL_RIGHT_ORDINARY_CREATOR
    } else {
        0
    };
pub const MEMORY_CONTROL_PROJECT_DESCRIPTOR_WORDS: usize = 5;
pub const MEMORY_CONTROL_RESERVATION_DESCRIPTOR_WORDS: usize = 2;
pub const MEMORY_CONTROL_PUBLISH_PINNED_DMA_WINDOW_DESCRIPTOR_WORDS: usize = 4;
pub const MEMORY_CONTROL_PUBLISH_BULK_BUFFER_WINDOW_DESCRIPTOR_WORDS: usize = 6;
#[cfg(feature = "c4-memory-import")]
pub const MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS: usize = C4_MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS;
#[cfg(not(feature = "c4-memory-import"))]
pub const MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS: usize = C3_MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS;
pub const MEMORY_CONTROL_DEVICE_LAYOUT_FLAG_WRITABLE: u64 = 1 << 0;
pub const MEMORY_CONTROL_PAGE_BYTES: u64 = 4096;

pub const fn is_memory_control_operation(operation: OperationId) -> bool {
    operation.0 >= MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT.0
        && (operation.0 <= MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW.0
            || (cfg!(feature = "c4-memory-import")
                && (operation.0 == MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS.0
                    || operation.0 == MEMORY_CONTROL_OPERATION_SOURCE_FACTORY.0
                    || operation.0 == MEMORY_CONTROL_OPERATION_ORDINARY_CREATOR.0)))
}

/// BootMonotonic Clock v2 is a normal typed Clock interface, not a new authority handle.
pub const BOOT_MONOTONIC_CLOCK_INTERFACE_ID: [u64; 2] =
    [0x534f_5342_4d43_4c4b, 0x0000_0000_0000_0001];
pub const BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION: u32 = 2;
pub const BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID: u64 = 0x534f_5343_4c4b_0002;
pub const CLOCK_OPERATION_NOW: OperationId = OperationId(1);
pub const CLOCK_RIGHT_READ_NOW: u64 = 1;

/// Endpoint v1 rights are part of the shared initial-handle and Native ABI vocabulary. The
/// provider and client ceilings remain disjoint even though both use `HandleType::Endpoint`.
/// Mechanical provider-only mint. Its fixed sixteen words are the original six-word header
/// (local key, interface ID[2], rights, budget, depth) and ten immutable public claim words.
pub const ENDPOINT_OPERATION_MINT_SERVICE_REFERENCE: OperationId = OperationId(0xffff_ff12);
pub const SERVICE_REFERENCE_OPERATION_RESOLVE: OperationId = OperationId(1);
/// Resolve only the machine-approved Environment issuer, without payload issuer authority.
pub const SERVICE_REFERENCE_OPERATION_RESOLVE_ENVIRONMENT_VIEW: OperationId = OperationId(4);
pub const SERVICE_REFERENCE_OPERATION_REVOKE: OperationId = OperationId(2);
/// Issuer-only one-shot protected SYSTEM Identity admission handoff.
pub const SERVICE_REFERENCE_OPERATION_HANDOFF_USER_ADMISSION: OperationId = OperationId(3);
pub const SERVICE_REFERENCE_FACT_WORDS: usize = 10;
pub const SERVICE_REFERENCE_FACT_BYTES: usize = SERVICE_REFERENCE_FACT_WORDS * 8;
pub const SERVICE_REFERENCE_MINT_BYTES: usize = (6 + SERVICE_REFERENCE_FACT_WORDS) * 8;
const _: () = assert!(SERVICE_REFERENCE_MINT_BYTES == 16 * 8
    && SERVICE_REFERENCE_MINT_BYTES <= MAX_DESCRIPTOR_WORDS as usize * 8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceReferenceMint {
    pub local_key: u64,
    pub interface_id: [u64; 2],
    pub rights: u64,
    pub operation_budget_ceiling: u64,
    pub delegation_depth: u8,
    /// Immutable public claims. Their fixed schema belongs to the object interface, never the kernel.
    pub facts: [u64; SERVICE_REFERENCE_FACT_WORDS],
}
impl ServiceReferenceMint {
    pub fn encode(self) -> Option<[u8; SERVICE_REFERENCE_MINT_BYTES]> {
        if self.local_key == 0 || self.interface_id == [0; 2] { return None; }
        let mut words = [0; 6 + SERVICE_REFERENCE_FACT_WORDS];
        words[..6].copy_from_slice(&[self.local_key, self.interface_id[0], self.interface_id[1], self.rights,
            self.operation_budget_ceiling, u64::from(self.delegation_depth)]);
        words[6..].copy_from_slice(&self.facts);
        let mut bytes = [0; SERVICE_REFERENCE_MINT_BYTES];
        for (out, word) in bytes.chunks_exact_mut(8).zip(words) { out.copy_from_slice(&word.to_le_bytes()); }
        Some(bytes)
    }
    pub fn decode(bytes: &[u8; SERVICE_REFERENCE_MINT_BYTES]) -> Option<Self> {
        let word = |i: usize| u64::from_le_bytes(bytes[i * 8..(i + 1) * 8].try_into().unwrap());
        let value = Self { local_key: word(0), interface_id: [word(1), word(2)], rights: word(3),
            operation_budget_ceiling: word(4), delegation_depth: u8::try_from(word(5)).ok()?,
            facts: core::array::from_fn(|i| word(6 + i)) };
        value.encode()?; Some(value)
    }
}

pub const SERVICE_REFERENCE_RESOLVE_BYTES: usize = crate::caller_source::OBSERVATION_BYTES + 16;

/// Expected issuer is a deployment comparison condition; only the target handle grants authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceReferenceResolve {
    pub issuer: crate::caller_source::CallerSource,
    pub interface_id: [u64; 2],
}
impl ServiceReferenceResolve {
    pub fn encode(self) -> Option<[u8; SERVICE_REFERENCE_RESOLVE_BYTES]> {
        crate::caller_source::CallerSource::new(self.issuer.source_object_id, self.issuer.instance)?;
        if self.interface_id == [0; 2] { return None; }
        let mut bytes = [0; SERVICE_REFERENCE_RESOLVE_BYTES];
        bytes[..48].copy_from_slice(&self.issuer.encode());
        bytes[48..56].copy_from_slice(&self.interface_id[0].to_le_bytes());
        bytes[56..64].copy_from_slice(&self.interface_id[1].to_le_bytes());
        Some(bytes)
    }
    pub fn decode(bytes: &[u8; SERVICE_REFERENCE_RESOLVE_BYTES]) -> Option<Self> {
        let value = Self { issuer: crate::caller_source::CallerSource::decode(&bytes[..48])?,
            interface_id: [u64::from_le_bytes(bytes[48..56].try_into().ok()?),
                u64::from_le_bytes(bytes[56..64].try_into().ok()?)] };
        value.encode()?; Some(value)
    }
}

pub const ENDPOINT_RIGHT_INVOKE: u64 = 1 << 0;
pub const ENDPOINT_RIGHT_SEND: u64 = 1 << 1;
pub const ENDPOINT_RIGHT_RECEIVE: u64 = 1 << 2;
pub const ENDPOINT_RIGHT_WAIT_RECEIVE: u64 = 1 << 3;

/// ProcessSelf v6 local control and sealed runtime context observations. The local address used by
/// SnapshotControlBuffer is consumed immediately in the caller's current AddressSpace and never
/// becomes an object identity or transferable fact.
pub const PROCESS_SELF_INTERFACE_ID: [u64; 2] = [0x534f_5350_524f_4353, 0x0000_0000_0000_0001];
pub const PROCESS_SELF_INTERFACE_REVISION: u32 = 6;
pub const PROCESS_SELF_OPERATION_SET_ID: u64 = 0x534f_5350_5243_0006;
pub const PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER: OperationId = OperationId(1);
pub const PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT: OperationId = OperationId(2);
pub const PROCESS_OPERATION_OBSERVE_RECLAIM: OperationId = OperationId(3);
pub const PROCESS_OPERATION_PROGRESS_RECLAIM: OperationId = OperationId(4);
pub const PROCESS_OPERATION_READ_COMPLETION: OperationId = OperationId(5);
pub const PROCESS_OPERATION_ACK_COMPLETION: OperationId = OperationId(6);
pub const PROCESS_OPERATION_STOP: OperationId = OperationId(7);
/// Create one bounded, anonymous ByteSource/ByteSink pair in the caller's ProcessSelf scope.
pub const PROCESS_OPERATION_CREATE_BYTE_CHANNEL: OperationId = OperationId(8);
/// Observe the paired NORMAL workspace instance without granting admission to it.
pub const PROCESS_OPERATION_OBSERVE_NORMAL_WORKSPACE: OperationId = OperationId(9);
/// Exact NORMAL BootRoot Assembler consumes the protected one-shot into its original LA table.
/// Optional inline1 ordinary u64 output receives the actual protected handoff key.
/// Success remains [local LaunchAuthority, observed UserId, expires_ticks].
pub const PROCESS_OPERATION_IMPORT_USER_ADMISSION: OperationId = OperationId(10);
/// Original BootRoot Assembler publishes current required-service readiness and fixes one boot cut.
/// inline1 is 0 (withdraw readiness) or 1 (ready); success [fixed cut or 0, ack cursor, ready].
pub const PROCESS_OPERATION_BOOT_CHECKPOINT: OperationId = OperationId(11);
/// Read-only exact-pair gate; success [SYSTEM boot cut, NORMAL boot cut, channel generation].
pub const PROCESS_OPERATION_OBSERVE_INTERACTIVE_GATE: OperationId = OperationId(12);
/// Explicit ProcessSelf spelling for code that names the interface at call sites.
pub const PROCESS_SELF_OPERATION_CREATE_BYTE_CHANNEL: OperationId =
    PROCESS_OPERATION_CREATE_BYTE_CHANNEL;
pub const PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER: u64 = 1;
pub const PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT: u64 = 1 << 1;
/// Existing default ProcessSelf/boot grant rights. Do not grow this mask for optional operations.
pub const PROCESS_KNOWN_RIGHTS: u64 =
    PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER | PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT;
/// Target coordination is granted only through PM's ordinary permit. It is deliberately
/// excluded from ProcessSelf/boot initial-handle rights and their ReadyContract digests.
pub const PROCESS_RIGHT_COORDINATE_RECLAIM: u64 = 1 << 2;
/// Separately granted right for ProcessSelf::CreateByteChannel. Existing grants do not gain it.
pub const PROCESS_RIGHT_CREATE_BYTE_CHANNEL: u64 = 1 << 3;
/// Separately granted read-only observation of the current protected NORMAL pair.
pub const PROCESS_RIGHT_OBSERVE_NORMAL_WORKSPACE: u64 = 1 << 4;
/// Separately approved only for the exact NORMAL BootRoot Assembler.
pub const PROCESS_RIGHT_IMPORT_USER_ADMISSION: u64 = 1 << 5;
/// Rights understood by ProcessSelf v6, excluding PM-only coordination.
pub const PROCESS_SELF_SUPPORTED_RIGHTS: u64 = PROCESS_KNOWN_RIGHTS
    | PROCESS_RIGHT_CREATE_BYTE_CHANNEL | PROCESS_RIGHT_OBSERVE_NORMAL_WORKSPACE
    | PROCESS_RIGHT_IMPORT_USER_ADMISSION;
/// One immutable ordinary snapshot fits the original one-page Buffer object.
pub const PROCESS_CONTROL_BUFFER_MAX_BYTES: u64 = 4096;

/// Typed wire projection of an ordinary process's reclaim phase.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessReclaimPhase {
    Prepared = 1,
    Live = 2,
    StartFailed = 3,
    ExitPending = 4,
    Reclaiming = 5,
    Completed = 6,
}

impl ProcessReclaimPhase {
    const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self::Prepared),
            2 => Some(Self::Live),
            3 => Some(Self::StartFailed),
            4 => Some(Self::ExitPending),
            5 => Some(Self::Reclaiming),
            6 => Some(Self::Completed),
            _ => None,
        }
    }
}

/// Result kind of one attempted reclaim step. Observe always reports `None`.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessReclaimBlocker {
    None = 0,
    Pending = 1,
    Unsupported = 2,
}

impl ProcessReclaimBlocker {
    const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::None),
            1 => Some(Self::Pending),
            2 => Some(Self::Unsupported),
            _ => None,
        }
    }
}

/// Canonical, authority-free projection of a target's ordinary reclaim state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessReclaimObservation {
    phase: ProcessReclaimPhase,
    pending: u8,
    blocker: ProcessReclaimBlocker,
    exit: u64,
    sequence: u64,
}

impl ProcessReclaimObservation {
    pub const PENDING_IPC: u8 = 1;
    pub const PENDING_DEVICE: u8 = 2;
    pub const PENDING_ADDRESS_SPACE: u8 = 4;
    pub const PENDING_BACKING: u8 = 8;
    const PENDING_MASK: u8 = 0x0f;

    pub const fn new(
        phase: ProcessReclaimPhase,
        pending: u8,
        blocker: ProcessReclaimBlocker,
        exit: u64,
        sequence: u64,
    ) -> Option<Self> {
        if pending & !Self::PENDING_MASK != 0
            || (pending & Self::PENDING_BACKING != 0
                && pending & Self::PENDING_ADDRESS_SPACE == 0)
        {
            return None;
        }
        match phase {
            ProcessReclaimPhase::Prepared
            | ProcessReclaimPhase::Live
            | ProcessReclaimPhase::StartFailed => {
                if pending != 0 || !matches!(blocker, ProcessReclaimBlocker::None) || exit != 0 || sequence != 0 {
                    return None;
                }
            }
            ProcessReclaimPhase::ExitPending | ProcessReclaimPhase::Reclaiming => {
                if exit == 0
                    || pending & Self::PENDING_ADDRESS_SPACE == 0
                    || (!matches!(blocker, ProcessReclaimBlocker::None) && pending == 0)
                {
                    return None;
                }
            }
            ProcessReclaimPhase::Completed => {
                if exit == 0
                    || sequence == 0
                    || pending != 0
                    || !matches!(blocker, ProcessReclaimBlocker::None)
                {
                    return None;
                }
            }
        }
        Some(Self { phase, pending, blocker, exit, sequence })
    }

    pub const fn phase(self) -> ProcessReclaimPhase { self.phase }
    pub const fn pending(self) -> u8 { self.pending }
    pub const fn blocker(self) -> ProcessReclaimBlocker { self.blocker }
    pub const fn exit(self) -> u64 { self.exit }
    pub const fn sequence(self) -> u64 { self.sequence }

    pub const fn to_result_words(self) -> [u64; 3] {
        let packed = self.phase as u64
            | ((self.pending as u64) << 8)
            | ((self.blocker as u64) << 12);
        [packed, self.exit, self.sequence]
    }

    pub const fn from_result_words(words: [u64; 3]) -> Option<Self> {
        let packed = words[0];
        if packed >> 14 != 0 { return None; }
        let phase = match ProcessReclaimPhase::from_raw((packed & 0xff) as u8) {
            Some(value) => value,
            None => return None,
        };
        let pending = ((packed >> 8) & 0x0f) as u8;
        let blocker = match ProcessReclaimBlocker::from_raw(((packed >> 12) & 0x03) as u8) {
            Some(value) => value,
            None => return None,
        };
        Self::new(phase, pending, blocker, words[1], words[2])
    }
}

/// Typed request decoded from the canonical Process reclaim operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessReclaimRequest {
    Observe,
    Progress { exit: u64, expected_sequence: u64 },
    ReadCompletion { exit: u64, output_va: u64 },
    AckCompletion { exit: u64 },
    Stop { lifecycle_epoch: u64 },
}

impl ProcessReclaimRequest {
    pub fn decode(request: CapInvokeRequest) -> Result<Self, KernelStatus> {
        if !matches!(request.target.decode(), Some(HandleParts { kind: HandleType::Process, .. }))
            || request.control.mode() != InvokeMode::Blocking
            || request.control.attachment_count() != 0
            || request.descriptor != RawHandle::INVALID
            || request.deadline.clock_epoch == 0
            || !request.deadline.is_well_formed()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        match request.control.operation() {
            PROCESS_OPERATION_OBSERVE_RECLAIM
                if request.control.inline_count() == 0 && request.inline_words == [0, 0] =>
            {
                Ok(Self::Observe)
            }
            PROCESS_OPERATION_PROGRESS_RECLAIM
                if request.control.inline_count() == 2 && request.inline_words[0] != 0 =>
            {
                Ok(Self::Progress { exit: request.inline_words[0], expected_sequence: request.inline_words[1] })
            }
            PROCESS_OPERATION_READ_COMPLETION
                if request.control.inline_count() == 2
                    && request.inline_words[0] != 0
                    && request.inline_words[1] != 0 =>
            {
                Ok(Self::ReadCompletion { exit: request.inline_words[0], output_va: request.inline_words[1] })
            }
            PROCESS_OPERATION_ACK_COMPLETION
                if request.control.inline_count() == 1
                    && request.inline_words[0] != 0
                    && request.inline_words[1] == 0 =>
            {
                Ok(Self::AckCompletion { exit: request.inline_words[0] })
            }
            PROCESS_OPERATION_STOP
                if request.control.inline_count() == 1
                    && request.inline_words[0] != 0
                    && request.inline_words[1] == 0 =>
            {
                Ok(Self::Stop { lifecycle_epoch: request.inline_words[0] })
            }
            _ => Err(KernelStatus::InvalidDescriptor),
        }
    }
}

/// Canonical result of acknowledging a completion relative to the target generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessCompletionAckOutcome {
    Acknowledged,
    HistoryReplaced { generation: u32 },
}

impl ProcessCompletionAckOutcome {
    pub const fn to_result_words(self) -> [u64; 3] {
        match self {
            Self::Acknowledged => [0, 0, 0],
            Self::HistoryReplaced { generation } => [1, generation as u64, 0],
        }
    }

    pub const fn from_result_words(words: [u64; 3], expected_generation: u32) -> Option<Self> {
        if expected_generation == 0 || expected_generation as u64 > RawHandle::GENERATION_MASK {
            return None;
        }
        match words {
            [0, 0, 0] => Some(Self::Acknowledged),
            [1, generation, 0]
                if expected_generation < RawHandle::GENERATION_MASK as u32
                    && generation > expected_generation as u64
                    && generation <= RawHandle::GENERATION_MASK =>
            {
                Some(Self::HistoryReplaced { generation: generation as u32 })
            }
            _ => None,
        }
    }
}

/// Authority-free observation returned only by an exact live BootRoot's own ProcessSelf handle.
/// It deliberately omits Process/ObjectRef and package-instance identities; callers cannot use it
/// to name or operate on another process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessBootContextObservation {
    boot_generation: u64,
    root_role: u64,
    system_workspace: u64,
}

impl ProcessBootContextObservation {
    pub const fn new(boot_generation: u64, root_role: u64, system_workspace: u64) -> Option<Self> {
        if boot_generation == 0 || root_role == 0 || system_workspace == 0 {
            None
        } else {
            Some(Self {
                boot_generation,
                root_role,
                system_workspace,
            })
        }
    }

    pub const fn boot_generation(self) -> u64 {
        self.boot_generation
    }

    pub const fn root_role(self) -> u64 {
        self.root_role
    }

    pub const fn system_workspace(self) -> u64 {
        self.system_workspace
    }

    pub const fn to_result_words(self) -> [u64; 3] {
        [self.boot_generation, self.root_role, self.system_workspace]
    }

    pub const fn from_result_words(words: [u64; 3]) -> Option<Self> {
        Self::new(words[0], words[1], words[2])
    }
}

/// Authority-free identity of the NORMAL instance from the current protected local pair.
/// The observation grants no admission and cannot name a Process or Endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessNormalWorkspaceObservation {
    workspace_id: u64,
    workspace_generation: u32,
}

impl ProcessNormalWorkspaceObservation {
    pub const fn new(workspace_id: u64, workspace_generation: u32) -> Option<Self> {
        if workspace_id == 0 || workspace_generation == 0 { None }
        else { Some(Self { workspace_id, workspace_generation }) }
    }

    pub const fn workspace_id(self) -> u64 { self.workspace_id }
    pub const fn workspace_generation(self) -> u32 { self.workspace_generation }
    pub const fn to_result_words(self) -> [u64; 3] {
        [self.workspace_id, self.workspace_generation as u64, 0]
    }
    pub const fn from_result_words(words: [u64; 3]) -> Option<Self> {
        if words[1] > u32::MAX as u64 || words[2] != 0 { return None; }
        Self::new(words[0], words[1] as u32)
    }
}

/// Original audit-window startup request and the cursor observed in the same kernel gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootCheckpointObservation { pub cut: u64, pub acknowledged_cut: u64, pub services_ready: bool }
impl BootCheckpointObservation {
    pub const fn from_result_words(words: [u64; 3]) -> Option<Self> {
        if words[2] > 1 || words[0] == 0 && words[2] != 0 { None }
        else { Some(Self { cut: words[0], acknowledged_cut: words[1], services_ready: words[2] == 1 }) }
    }
    pub const fn pending(self) -> bool { self.cut > self.acknowledged_cut }
}

/// A current exact-pair gate observation. The cuts are facts; no capability is returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InteractiveGateObservation { system_cut: u64, normal_cut: u64, channel_generation: u64 }
impl InteractiveGateObservation {
    pub const fn from_result_words(words: [u64; 3]) -> Option<Self> {
        if words[0] == 0 || words[1] == 0 || words[2] == 0 { None }
        else { Some(Self { system_cut: words[0], normal_cut: words[1], channel_generation: words[2] }) }
    }
    pub const fn system_cut(self) -> u64 { self.system_cut }
    pub const fn normal_cut(self) -> u64 { self.normal_cut }
    pub const fn channel_generation(self) -> u64 { self.channel_generation }
}

/// Buffer v1 rights. `BindDma` is deliberately separate from ordinary data access: only an
/// MM-backed window with a live SYSTEM-MM pin may carry it. Kernel-owned control snapshots carry
/// Read only and can therefore never be reinterpreted as DMA backing.
pub const BUFFER_RIGHT_READ: u64 = 1 << 0;
pub const BUFFER_RIGHT_WRITE: u64 = 1 << 1;
pub const BUFFER_RIGHT_BIND_DMA: u64 = 1 << 2;
pub const BUFFER_KNOWN_RIGHTS: u64 = BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE | BUFFER_RIGHT_BIND_DMA;
/// Observe the current provider-local mapping of an invocation-scoped MM-backed Buffer.
/// This operation never creates a mapping and is unavailable for control and DMA-window Buffers.
pub const BUFFER_OPERATION_DESCRIBE_LOCAL_WINDOW: OperationId = OperationId(1);
/// Copy immutable control bytes into the current caller's checked writable range.
pub const BUFFER_OPERATION_READ_CONTROL: OperationId = OperationId(2);
pub const BUFFER_CONTROL_READ_MAX_BYTES: usize = 480;
pub const fn buffer_control_read_range(packed:u64)->Option<(u64,usize)> {
 let length=packed as u32 as usize;
 if length==0||length>BUFFER_CONTROL_READ_MAX_BYTES {None} else {Some((packed>>32,length))}
}
pub const BUFFER_LOCAL_WINDOW_PAGE_BYTES: u64 = 4096;

/// Authority-free observation of one already-published provider-local bulk Buffer mapping.
/// `access` uses only the Buffer Read/Write bits; BindDma and all reserved bits are invalid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferLocalWindowObservation {
    gva: u64,
    length: u64,
    access: u64,
}

impl BufferLocalWindowObservation {
    pub const fn new(gva: u64, length: u64, access: u64) -> Option<Self> {
        if gva == 0
            || gva % BUFFER_LOCAL_WINDOW_PAGE_BYTES != 0
            || length == 0
            || length % BUFFER_LOCAL_WINDOW_PAGE_BYTES != 0
            || gva.checked_add(length).is_none()
            || (access != BUFFER_RIGHT_READ && access != BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE)
        {
            return None;
        }
        Some(Self {
            gva,
            length,
            access,
        })
    }

    pub const fn gva(self) -> u64 {
        self.gva
    }

    pub const fn length(self) -> u64 {
        self.length
    }

    pub const fn access(self) -> u64 {
        self.access
    }

    pub const fn to_result_words(self) -> [u64; 3] {
        [self.gva, self.length, self.access]
    }

    pub const fn from_result_words(words: [u64; 3]) -> Option<Self> {
        Self::new(words[0], words[1], words[2])
    }
}

/// DeviceHandle v1 provider operations. Operation zero stays invalid; the high meta range remains
/// owned by the kernel-wide Close/Restrict/Duplicate contract.
pub const DEVICE_OPERATION_MAP_MMIO: OperationId = OperationId(1);
pub const DEVICE_OPERATION_UNMAP_MMIO: OperationId = OperationId(2);
pub const DEVICE_OPERATION_BIND_DMA: OperationId = OperationId(3);
pub const DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT: OperationId = OperationId(4);
pub const DEVICE_OPERATION_DESCRIBE_BLOCK_NAMESPACE: OperationId = OperationId(5);
pub const DEVICE_MMIO_MAP_DESCRIPTOR_BYTES: usize = 56;
pub const DEVICE_MMIO_MAP_FLAG_WRITABLE: u32 = 1 << 0;
pub const DEVICE_DMA_BIND_DESCRIPTOR_BYTES: usize = 40;
pub const DEVICE_READY_INTERRUPT_PENDING: u32 = 1 << 0;
pub const DEVICE_READY_TERMINAL: u32 = 1 << 1;
pub const DEVICE_READY_MASK: u32 = DEVICE_READY_INTERRUPT_PENDING | DEVICE_READY_TERMINAL;

/// Machine-policy projection of the one M1 normal block suffix. The Device operation that
/// returns this value is read-only; the observation is not a lease, range capability or physical
/// address. The driver must still compare `logical_block_bytes` with one stable VirtIO config
/// snapshot and prove `physical_capacity_blocks > physical_start_lba` before publishing Ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceBlockNamespaceObservation {
    physical_start_lba: u64,
    logical_block_bytes: u32,
}

impl DeviceBlockNamespaceObservation {
    pub const fn new(physical_start_lba: u64, logical_block_bytes: u32) -> Option<Self> {
        if physical_start_lba == 0
            || logical_block_bytes < 512
            || logical_block_bytes > 4096
            || !logical_block_bytes.is_power_of_two()
        {
            None
        } else {
            Some(Self {
                physical_start_lba,
                logical_block_bytes,
            })
        }
    }

    pub const fn physical_start_lba(self) -> u64 {
        self.physical_start_lba
    }

    pub const fn logical_block_bytes(self) -> u32 {
        self.logical_block_bytes
    }

    pub const fn normal_capacity_blocks(self, physical_capacity_blocks: u64) -> Option<u64> {
        if physical_capacity_blocks <= self.physical_start_lba {
            None
        } else {
            Some(physical_capacity_blocks - self.physical_start_lba)
        }
    }

    pub const fn physical_lba(self, logical_lba: u64) -> Option<u64> {
        self.physical_start_lba.checked_add(logical_lba)
    }

    pub const fn to_result_words(self) -> [u64; 3] {
        [self.physical_start_lba, self.logical_block_bytes as u64, 0]
    }

    pub const fn from_result_words(words: [u64; 3]) -> Option<Self> {
        if words[1] > u32::MAX as u64 || words[2] != 0 {
            None
        } else {
            Self::new(words[0], words[1] as u32)
        }
    }
}

/// SYSTEM MM `VirtualLayoutRegistry` 中一次 generation-qualified runtime range reservation。
///
/// 这个值只定位 kernel 已从受信 MM adapter 投影的记录，不是 capability，也不授予映射
/// 权。Device MMIO、MM-backed Buffer 等用途共享同一 slot/generation 名字空间，不能把
/// 同一 identity 按另一用途重新解释。低 32 位是 registry slot，高 32 位是 generation；
/// generation 0 永不签发，耗尽的 slot 必须退役而不能回绕。
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VirtualLayoutReservationId(u64);

impl VirtualLayoutReservationId {
    pub const fn new(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self(slot as u64 | ((generation as u64) << 32)))
        }
    }

    pub const fn from_raw(raw: u64) -> Option<Self> {
        Self::new(raw as u32, (raw >> 32) as u32)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }

    pub const fn slot(self) -> u32 {
        self.0 as u32
    }

    pub const fn generation(self) -> u32 {
        (self.0 >> 32) as u32
    }
}

/// Descriptor-local selector for one kernel AddressSpace generation. It is never a capability;
/// the active MemoryControl binding and kernel lifecycle authority independently validate it.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MemoryControlAddressSpaceIdentity(u64);

impl MemoryControlAddressSpaceIdentity {
    pub const fn new(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self(slot as u64 | ((generation as u64) << 32)))
        }
    }

    pub const fn from_raw(raw: u64) -> Option<Self> {
        Self::new(raw as u32, (raw >> 32) as u32)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }

    pub const fn slot(self) -> u32 {
        self.0 as u32
    }

    pub const fn generation(self) -> u32 {
        (self.0 >> 32) as u32
    }
}

/// Descriptor-local selector for one kernel Process generation. It is never a capability; the
/// active MemoryControl binding and authenticated SystemMemory sender independently validate it.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MemoryControlProcessIdentity(u64);

impl MemoryControlProcessIdentity {
    pub const fn new(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self(slot as u64 | ((generation as u64) << 32)))
        }
    }

    pub const fn from_raw(raw: u64) -> Option<Self> {
        Self::new(raw as u32, (raw >> 32) as u32)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }

    pub const fn slot(self) -> u32 {
        self.0 as u32
    }

    pub const fn generation(self) -> u32 {
        (self.0 >> 32) as u32
    }
}

/// Non-authoritative selector for one machine-owned driver DMA-window profile.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DmaWindowProfileKey(u64);

impl DmaWindowProfileKey {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw == 0 {
            None
        } else {
            Some(Self(raw))
        }
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Non-authoritative selector for one machine-owned ordinary bulk Buffer profile.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BulkBufferProfileKey(u64);

impl BulkBufferProfileKey {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw == 0 {
            None
        } else {
            Some(Self(raw))
        }
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Canonical device-layout descriptor payload for MemoryControl v3. The fixed register image only references
/// an immutable Buffer; this type owns the exact little-endian word interpretation of that Buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryControlDeviceLayoutRequest {
    Project {
        address_space: MemoryControlAddressSpaceIdentity,
        reservation: VirtualLayoutReservationId,
        gva: u64,
        length: u64,
        writable: bool,
    },
    Cancel {
        address_space: MemoryControlAddressSpaceIdentity,
        reservation: VirtualLayoutReservationId,
    },
    Observe {
        address_space: MemoryControlAddressSpaceIdentity,
        reservation: VirtualLayoutReservationId,
    },
    AcknowledgeRelease {
        address_space: MemoryControlAddressSpaceIdentity,
        reservation: VirtualLayoutReservationId,
    },
}

impl MemoryControlDeviceLayoutRequest {
    pub const fn operation(self) -> OperationId {
        match self {
            Self::Project { .. } => MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT,
            Self::Cancel { .. } => MEMORY_CONTROL_OPERATION_CANCEL_DEVICE_LAYOUT,
            Self::Observe { .. } => MEMORY_CONTROL_OPERATION_OBSERVE_DEVICE_LAYOUT,
            Self::AcknowledgeRelease { .. } => {
                MEMORY_CONTROL_OPERATION_ACKNOWLEDGE_DEVICE_LAYOUT_RELEASE
            }
        }
    }

    pub const fn word_count(self) -> usize {
        match self {
            Self::Project { .. } => MEMORY_CONTROL_PROJECT_DESCRIPTOR_WORDS,
            Self::Cancel { .. } | Self::Observe { .. } | Self::AcknowledgeRelease { .. } => {
                MEMORY_CONTROL_RESERVATION_DESCRIPTOR_WORDS
            }
        }
    }

    pub const fn operation_units(self) -> u64 {
        match self {
            Self::Project { length, .. } => length / MEMORY_CONTROL_PAGE_BYTES,
            Self::Cancel { .. } | Self::Observe { .. } | Self::AcknowledgeRelease { .. } => 1,
        }
    }

    pub const fn to_words(self) -> [u64; C3_MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS] {
        match self {
            Self::Project {
                address_space,
                reservation,
                gva,
                length,
                writable,
            } => [
                address_space.raw(),
                reservation.raw(),
                gva,
                length,
                if writable {
                    MEMORY_CONTROL_DEVICE_LAYOUT_FLAG_WRITABLE
                } else {
                    0
                },
                0,
            ],
            Self::Cancel {
                address_space,
                reservation,
            }
            | Self::Observe {
                address_space,
                reservation,
            }
            | Self::AcknowledgeRelease {
                address_space,
                reservation,
            } => [address_space.raw(), reservation.raw(), 0, 0, 0, 0],
        }
    }

    pub fn decode(operation: OperationId, words: &[u64]) -> Result<Self, KernelStatus> {
        let expected_words = if operation == MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT {
            MEMORY_CONTROL_PROJECT_DESCRIPTOR_WORDS
        } else if operation == MEMORY_CONTROL_OPERATION_CANCEL_DEVICE_LAYOUT
            || operation == MEMORY_CONTROL_OPERATION_OBSERVE_DEVICE_LAYOUT
            || operation == MEMORY_CONTROL_OPERATION_ACKNOWLEDGE_DEVICE_LAYOUT_RELEASE
        {
            MEMORY_CONTROL_RESERVATION_DESCRIPTOR_WORDS
        } else {
            return Err(KernelStatus::UnsupportedOperation);
        };
        if words.len() != expected_words {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let address_space = MemoryControlAddressSpaceIdentity::from_raw(words[0])
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let reservation = VirtualLayoutReservationId::from_raw(words[1])
            .ok_or(KernelStatus::InvalidDescriptor)?;
        match operation {
            MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT => {
                let gva = words[2];
                let length = words[3];
                let flags = words[4];
                if gva == 0
                    || length == 0
                    || gva % MEMORY_CONTROL_PAGE_BYTES != 0
                    || length % MEMORY_CONTROL_PAGE_BYTES != 0
                    || gva.checked_add(length).is_none()
                    || flags & !MEMORY_CONTROL_DEVICE_LAYOUT_FLAG_WRITABLE != 0
                {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                Ok(Self::Project {
                    address_space,
                    reservation,
                    gva,
                    length,
                    writable: flags & MEMORY_CONTROL_DEVICE_LAYOUT_FLAG_WRITABLE != 0,
                })
            }
            MEMORY_CONTROL_OPERATION_CANCEL_DEVICE_LAYOUT => Ok(Self::Cancel {
                address_space,
                reservation,
            }),
            MEMORY_CONTROL_OPERATION_OBSERVE_DEVICE_LAYOUT => Ok(Self::Observe {
                address_space,
                reservation,
            }),
            MEMORY_CONTROL_OPERATION_ACKNOWLEDGE_DEVICE_LAYOUT_RELEASE => {
                Ok(Self::AcknowledgeRelease {
                    address_space,
                    reservation,
                })
            }
            _ => unreachable!("known MemoryControl operation was classified above"),
        }
    }
}

/// Canonical descriptor for MemoryControl v3 `PublishPinnedDmaWindow`.
///
/// All four words are selectors into facts already owned by the active SYSTEM MM and the sealed
/// BootGeneration policy. No address, page list, MemoryObject or requested rights cross this ABI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlPublishPinnedDmaWindowRequest {
    address_space: MemoryControlAddressSpaceIdentity,
    process: MemoryControlProcessIdentity,
    request_id: u64,
    profile_key: DmaWindowProfileKey,
}

/// Canonical descriptor for MemoryControl v3 `PublishBulkBufferWindow`.
///
/// The owner and profile are selectors into the sealed machine policy. For a local Endpoint,
/// MM chooses the provider reservation/GVA and the kernel derives the provider mapping. A peer
/// Endpoint has no local provider mapping: both provider words are zero, and the kernel derives
/// its source-only Buffer from the same sealed profile and owner window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlPublishBulkBufferWindowRequest {
    owner_address_space: MemoryControlAddressSpaceIdentity,
    owner_process: MemoryControlProcessIdentity,
    request_id: u64,
    profile_key: BulkBufferProfileKey,
    #[cfg(feature = "c4-memory-import")]
    provider_reservation: Option<VirtualLayoutReservationId>,
    #[cfg(not(feature = "c4-memory-import"))]
    provider_reservation: VirtualLayoutReservationId,
    provider_gva: u64,
}

impl MemoryControlPublishBulkBufferWindowRequest {
    pub const fn new(
        owner_address_space: MemoryControlAddressSpaceIdentity,
        owner_process: MemoryControlProcessIdentity,
        request_id: u64,
        profile_key: BulkBufferProfileKey,
        provider_reservation: VirtualLayoutReservationId,
        provider_gva: u64,
    ) -> Option<Self> {
        if request_id == 0 || provider_gva == 0 || provider_gva % MEMORY_CONTROL_PAGE_BYTES != 0 {
            None
        } else {
            Some(Self {
                owner_address_space,
                owner_process,
                request_id,
                profile_key,
                provider_reservation: {
                    #[cfg(feature = "c4-memory-import")]
                    { Some(provider_reservation) }
                    #[cfg(not(feature = "c4-memory-import"))]
                    { provider_reservation }
                },
                provider_gva,
            })
        }
    }

    #[cfg(feature = "c4-memory-import")]
    pub const fn new_peer_source(
        owner_address_space: MemoryControlAddressSpaceIdentity,
        owner_process: MemoryControlProcessIdentity,
        request_id: u64,
        profile_key: BulkBufferProfileKey,
    ) -> Option<Self> {
        if request_id == 0 {
            None
        } else {
            Some(Self {
                owner_address_space,
                owner_process,
                request_id,
                profile_key,
                provider_reservation: None,
                provider_gva: 0,
            })
        }
    }

    pub const fn to_words(
        self,
    ) -> [u64; MEMORY_CONTROL_PUBLISH_BULK_BUFFER_WINDOW_DESCRIPTOR_WORDS] {
        [
            self.owner_address_space.raw(),
            self.owner_process.raw(),
            self.request_id,
            self.profile_key.raw(),
            {
                #[cfg(feature = "c4-memory-import")]
                { match self.provider_reservation {
                    Some(reservation) => reservation.raw(),
                    None => 0,
                } }
                #[cfg(not(feature = "c4-memory-import"))]
                { self.provider_reservation.raw() }
            },
            self.provider_gva,
        ]
    }

    pub const fn owner_address_space(self) -> MemoryControlAddressSpaceIdentity {
        self.owner_address_space
    }

    pub const fn owner_process(self) -> MemoryControlProcessIdentity {
        self.owner_process
    }

    pub const fn request_id(self) -> u64 {
        self.request_id
    }

    pub const fn profile_key(self) -> BulkBufferProfileKey {
        self.profile_key
    }

    #[cfg(feature = "c4-memory-import")]
    pub const fn provider_reservation(self) -> Option<VirtualLayoutReservationId> {
        self.provider_reservation
    }

    #[cfg(not(feature = "c4-memory-import"))]
    pub const fn provider_reservation(self) -> VirtualLayoutReservationId {
        self.provider_reservation
    }

    #[cfg(feature = "c4-memory-import")]
    pub const fn is_peer_source(self) -> bool {
        self.provider_reservation.is_none()
    }

    pub const fn provider_gva(self) -> u64 {
        self.provider_gva
    }

    pub fn decode(words: &[u64]) -> Result<Self, KernelStatus> {
        if words.len() != MEMORY_CONTROL_PUBLISH_BULK_BUFFER_WINDOW_DESCRIPTOR_WORDS {
            return Err(KernelStatus::InvalidDescriptor);
        }
        #[cfg(feature = "c4-memory-import")]
        {
        let owner_address_space = MemoryControlAddressSpaceIdentity::from_raw(words[0])
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let owner_process = MemoryControlProcessIdentity::from_raw(words[1])
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let profile_key = BulkBufferProfileKey::new(words[3])
            .ok_or(KernelStatus::InvalidDescriptor)?;
        match (words[4], words[5]) {
            (0, 0) => Self::new_peer_source(
                owner_address_space, owner_process, words[2], profile_key,
            ),
            (0, _) | (_, 0) => None,
            (reservation, gva) => Self::new(
                owner_address_space,
                owner_process,
                words[2],
                profile_key,
                VirtualLayoutReservationId::from_raw(reservation)
                    .ok_or(KernelStatus::InvalidDescriptor)?,
                gva,
            ),
        }
        .ok_or(KernelStatus::InvalidDescriptor)
        }
        #[cfg(not(feature = "c4-memory-import"))]
        {
            Self::new(
                MemoryControlAddressSpaceIdentity::from_raw(words[0])
                    .ok_or(KernelStatus::InvalidDescriptor)?,
                MemoryControlProcessIdentity::from_raw(words[1])
                    .ok_or(KernelStatus::InvalidDescriptor)?,
                words[2],
                BulkBufferProfileKey::new(words[3]).ok_or(KernelStatus::InvalidDescriptor)?,
                VirtualLayoutReservationId::from_raw(words[4])
                    .ok_or(KernelStatus::InvalidDescriptor)?,
                words[5],
            )
            .ok_or(KernelStatus::InvalidDescriptor)
        }
    }
}

impl MemoryControlPublishPinnedDmaWindowRequest {
    pub const fn new(
        address_space: MemoryControlAddressSpaceIdentity,
        process: MemoryControlProcessIdentity,
        request_id: u64,
        profile_key: DmaWindowProfileKey,
    ) -> Option<Self> {
        if request_id == 0 {
            None
        } else {
            Some(Self {
                address_space,
                process,
                request_id,
                profile_key,
            })
        }
    }

    pub const fn to_words(
        self,
    ) -> [u64; MEMORY_CONTROL_PUBLISH_PINNED_DMA_WINDOW_DESCRIPTOR_WORDS] {
        [
            self.address_space.raw(),
            self.process.raw(),
            self.request_id,
            self.profile_key.raw(),
        ]
    }

    pub const fn address_space(self) -> MemoryControlAddressSpaceIdentity {
        self.address_space
    }

    pub const fn process(self) -> MemoryControlProcessIdentity {
        self.process
    }

    pub const fn request_id(self) -> u64 {
        self.request_id
    }

    pub const fn profile_key(self) -> DmaWindowProfileKey {
        self.profile_key
    }

    pub fn decode(words: &[u64]) -> Result<Self, KernelStatus> {
        if words.len() != MEMORY_CONTROL_PUBLISH_PINNED_DMA_WINDOW_DESCRIPTOR_WORDS {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::new(
            MemoryControlAddressSpaceIdentity::from_raw(words[0])
                .ok_or(KernelStatus::InvalidDescriptor)?,
            MemoryControlProcessIdentity::from_raw(words[1])
                .ok_or(KernelStatus::InvalidDescriptor)?,
            words[2],
            DmaWindowProfileKey::new(words[3]).ok_or(KernelStatus::InvalidDescriptor)?,
        )
        .ok_or(KernelStatus::InvalidDescriptor)
    }
}

/// Stable observation phases returned by MemoryControl::ObserveDeviceLayoutReservation.
#[repr(u64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryControlDeviceLayoutPhase {
    DeviceReserved = 1,
    Prepared = 2,
    DeviceLive = 3,
    DeviceClosing = 4,
    Released = 5,
}

impl MemoryControlDeviceLayoutPhase {
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            1 => Some(Self::DeviceReserved),
            2 => Some(Self::Prepared),
            3 => Some(Self::DeviceLive),
            4 => Some(Self::DeviceClosing),
            5 => Some(Self::Released),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlDeviceLayoutObservation {
    pub phase: MemoryControlDeviceLayoutPhase,
    pub attachment_slot: Option<u32>,
    pub attachment_generation: Option<u32>,
    pub mapping_id: Option<u64>,
}

impl MemoryControlDeviceLayoutObservation {
    pub const fn new(
        phase: MemoryControlDeviceLayoutPhase,
        attachment_slot: Option<u32>,
        attachment_generation: Option<u32>,
        mapping_id: Option<u64>,
    ) -> Option<Self> {
        let has_binding = matches!(
            phase,
            MemoryControlDeviceLayoutPhase::Prepared
                | MemoryControlDeviceLayoutPhase::DeviceLive
                | MemoryControlDeviceLayoutPhase::DeviceClosing
        );
        if has_binding {
            if attachment_slot.is_none()
                || !matches!(attachment_generation, Some(generation) if generation != 0)
                || !matches!(mapping_id, Some(mapping) if mapping != 0)
            {
                return None;
            }
        } else if attachment_slot.is_some()
            || attachment_generation.is_some()
            || mapping_id.is_some()
        {
            return None;
        }
        Some(Self {
            phase,
            attachment_slot,
            attachment_generation,
            mapping_id,
        })
    }

    pub const fn to_result_words(self) -> [u64; 3] {
        let attachment = match (self.attachment_slot, self.attachment_generation) {
            (Some(slot), Some(generation)) => slot as u64 | ((generation as u64) << 32),
            _ => 0,
        };
        let mapping = match self.mapping_id {
            Some(mapping) => mapping,
            None => 0,
        };
        [self.phase as u64, attachment, mapping]
    }

    pub const fn from_result_words(words: [u64; 3]) -> Option<Self> {
        let phase = match MemoryControlDeviceLayoutPhase::from_raw(words[0]) {
            Some(phase) => phase,
            None => return None,
        };
        let attachment_slot = if words[1] == 0 {
            None
        } else {
            Some(words[1] as u32)
        };
        let attachment_generation = if words[1] == 0 {
            None
        } else {
            Some((words[1] >> 32) as u32)
        };
        let mapping_id = if words[2] == 0 { None } else { Some(words[2]) };
        Self::new(phase, attachment_slot, attachment_generation, mapping_id)
    }
}

/// Native Device v1 MapMmio descriptor. This is a declaration of one driver-virtual mapping
/// requirement, not a physical mapping authority: AddressSpace/workspace/lease and all guest/host
/// physical addresses plus the private gateway operation are deliberately absent.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceMmioMapDescriptor {
    interface_revision: u32,
    descriptor_bytes: u16,
    window_index: u16,
    flags: u32,
    reserved: u32,
    mapping_key: u64,
    layout_reservation: u64,
    window_offset: u64,
    gva: u64,
    length: u64,
}

impl DeviceMmioMapDescriptor {
    pub const BYTE_LEN: usize = DEVICE_MMIO_MAP_DESCRIPTOR_BYTES;

    pub const fn new(
        window_index: u16,
        mapping_key: u64,
        layout_reservation: VirtualLayoutReservationId,
        window_offset: u64,
        gva: u64,
        length: u64,
        writable: bool,
    ) -> Option<Self> {
        let descriptor = Self {
            interface_revision: crate::device_gateway::DEVICE_INTERFACE_REVISION,
            descriptor_bytes: Self::BYTE_LEN as u16,
            window_index,
            flags: if writable {
                DEVICE_MMIO_MAP_FLAG_WRITABLE
            } else {
                0
            },
            reserved: 0,
            mapping_key,
            layout_reservation: layout_reservation.raw(),
            window_offset,
            gva,
            length,
        };
        if descriptor.is_well_formed() {
            Some(descriptor)
        } else {
            None
        }
    }

    pub const fn is_well_formed(self) -> bool {
        self.interface_revision == crate::device_gateway::DEVICE_INTERFACE_REVISION
            && self.descriptor_bytes as usize == Self::BYTE_LEN
            && self.flags & !DEVICE_MMIO_MAP_FLAG_WRITABLE == 0
            && self.reserved == 0
            && self.mapping_key != 0
            && VirtualLayoutReservationId::from_raw(self.layout_reservation).is_some()
            && self.window_offset % crate::device_gateway::DEVICE_PAGE_BYTES == 0
            && self.gva % crate::device_gateway::DEVICE_PAGE_BYTES == 0
            && self.length != 0
            && self.length % crate::device_gateway::DEVICE_PAGE_BYTES == 0
            && self.window_offset.checked_add(self.length).is_some()
            && self.gva.checked_add(self.length).is_some()
    }

    pub const fn window_index(self) -> u16 {
        self.window_index
    }

    pub const fn mapping_key(self) -> u64 {
        self.mapping_key
    }

    pub const fn layout_reservation(self) -> Option<VirtualLayoutReservationId> {
        VirtualLayoutReservationId::from_raw(self.layout_reservation)
    }

    pub const fn window_offset(self) -> u64 {
        self.window_offset
    }

    pub const fn gva(self) -> u64 {
        self.gva
    }

    pub const fn length(self) -> u64 {
        self.length
    }

    pub const fn writable(self) -> bool {
        self.flags & DEVICE_MMIO_MAP_FLAG_WRITABLE != 0
    }

    pub const fn from_le_bytes(bytes: [u8; Self::BYTE_LEN]) -> Self {
        Self {
            interface_revision: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            descriptor_bytes: u16::from_le_bytes([bytes[4], bytes[5]]),
            window_index: u16::from_le_bytes([bytes[6], bytes[7]]),
            flags: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            reserved: u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
            mapping_key: u64::from_le_bytes([
                bytes[16], bytes[17], bytes[18], bytes[19], bytes[20], bytes[21], bytes[22],
                bytes[23],
            ]),
            layout_reservation: u64::from_le_bytes([
                bytes[24], bytes[25], bytes[26], bytes[27], bytes[28], bytes[29], bytes[30],
                bytes[31],
            ]),
            window_offset: u64::from_le_bytes([
                bytes[32], bytes[33], bytes[34], bytes[35], bytes[36], bytes[37], bytes[38],
                bytes[39],
            ]),
            gva: u64::from_le_bytes([
                bytes[40], bytes[41], bytes[42], bytes[43], bytes[44], bytes[45], bytes[46],
                bytes[47],
            ]),
            length: u64::from_le_bytes([
                bytes[48], bytes[49], bytes[50], bytes[51], bytes[52], bytes[53], bytes[54],
                bytes[55],
            ]),
        }
    }

    pub fn to_le_bytes(self) -> [u8; Self::BYTE_LEN] {
        let mut bytes = [0u8; Self::BYTE_LEN];
        bytes[0..4].copy_from_slice(&self.interface_revision.to_le_bytes());
        bytes[4..6].copy_from_slice(&self.descriptor_bytes.to_le_bytes());
        bytes[6..8].copy_from_slice(&self.window_index.to_le_bytes());
        bytes[8..12].copy_from_slice(&self.flags.to_le_bytes());
        bytes[12..16].copy_from_slice(&self.reserved.to_le_bytes());
        bytes[16..24].copy_from_slice(&self.mapping_key.to_le_bytes());
        bytes[24..32].copy_from_slice(&self.layout_reservation.to_le_bytes());
        bytes[32..40].copy_from_slice(&self.window_offset.to_le_bytes());
        bytes[40..48].copy_from_slice(&self.gva.to_le_bytes());
        bytes[48..56].copy_from_slice(&self.length.to_le_bytes());
        bytes
    }
}

const _: () = assert!(core::mem::size_of::<DeviceMmioMapDescriptor>() == 56);

/// Native Device v1 BindDma descriptor. `buffer_handle` is resolved only in the current driver
/// HandleTable; it is not an attachment, and none of its fields is a pin, a physical-page list,
/// or an authority.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceDmaBindDescriptor {
    interface_revision: u32,
    descriptor_bytes: u16,
    direction: u8,
    flags: u8,
    binding_key: u64,
    buffer_handle: u64,
    buffer_offset: u64,
    length: u64,
}

impl DeviceDmaBindDescriptor {
    pub const BYTE_LEN: usize = DEVICE_DMA_BIND_DESCRIPTOR_BYTES;

    pub const fn new(
        binding_key: u64,
        buffer_handle: RawHandle,
        buffer_offset: u64,
        length: u64,
        direction: crate::device_gateway::DmaDirection,
    ) -> Option<Self> {
        let descriptor = Self {
            interface_revision: crate::device_gateway::DEVICE_INTERFACE_REVISION,
            descriptor_bytes: Self::BYTE_LEN as u16,
            direction: direction as u8,
            flags: 0,
            binding_key,
            buffer_handle: buffer_handle.raw(),
            buffer_offset,
            length,
        };
        if descriptor.is_well_formed() {
            Some(descriptor)
        } else {
            None
        }
    }

    pub const fn is_well_formed(self) -> bool {
        let buffer_is_typed = match RawHandle::from_raw_unchecked(self.buffer_handle).decode() {
            Some(parts) => matches!(parts.kind, HandleType::Buffer),
            None => false,
        };
        self.interface_revision == crate::device_gateway::DEVICE_INTERFACE_REVISION
            && self.descriptor_bytes as usize == Self::BYTE_LEN
            && crate::device_gateway::DmaDirection::from_raw(self.direction).is_some()
            && self.flags == 0
            && self.binding_key != 0
            && buffer_is_typed
            && self.buffer_offset % crate::device_gateway::DEVICE_PAGE_BYTES == 0
            && self.length != 0
            && self.length % crate::device_gateway::DEVICE_PAGE_BYTES == 0
            && self.buffer_offset.checked_add(self.length).is_some()
    }

    pub const fn binding_key(self) -> u64 {
        self.binding_key
    }

    pub const fn buffer_handle(self) -> RawHandle {
        RawHandle::from_raw_unchecked(self.buffer_handle)
    }

    pub const fn buffer_offset(self) -> u64 {
        self.buffer_offset
    }

    pub const fn length(self) -> u64 {
        self.length
    }

    pub const fn direction(self) -> Option<crate::device_gateway::DmaDirection> {
        crate::device_gateway::DmaDirection::from_raw(self.direction)
    }

    pub const fn from_le_bytes(bytes: [u8; Self::BYTE_LEN]) -> Self {
        Self {
            interface_revision: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            descriptor_bytes: u16::from_le_bytes([bytes[4], bytes[5]]),
            direction: bytes[6],
            flags: bytes[7],
            binding_key: u64::from_le_bytes([
                bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14],
                bytes[15],
            ]),
            buffer_handle: u64::from_le_bytes([
                bytes[16], bytes[17], bytes[18], bytes[19], bytes[20], bytes[21], bytes[22],
                bytes[23],
            ]),
            buffer_offset: u64::from_le_bytes([
                bytes[24], bytes[25], bytes[26], bytes[27], bytes[28], bytes[29], bytes[30],
                bytes[31],
            ]),
            length: u64::from_le_bytes([
                bytes[32], bytes[33], bytes[34], bytes[35], bytes[36], bytes[37], bytes[38],
                bytes[39],
            ]),
        }
    }

    pub fn to_le_bytes(self) -> [u8; Self::BYTE_LEN] {
        let mut bytes = [0u8; Self::BYTE_LEN];
        bytes[0..4].copy_from_slice(&self.interface_revision.to_le_bytes());
        bytes[4..6].copy_from_slice(&self.descriptor_bytes.to_le_bytes());
        bytes[6] = self.direction;
        bytes[7] = self.flags;
        bytes[8..16].copy_from_slice(&self.binding_key.to_le_bytes());
        bytes[16..24].copy_from_slice(&self.buffer_handle.to_le_bytes());
        bytes[24..32].copy_from_slice(&self.buffer_offset.to_le_bytes());
        bytes[32..40].copy_from_slice(&self.length.to_le_bytes());
        bytes
    }
}

const _: () = assert!(core::mem::size_of::<DeviceDmaBindDescriptor>() == 40);

/// `cap_invoke` 的传输方式。
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvokeMode {
    Blocking = 0,
    Start = 1,
    Send = 2,
    Receive = 3,
}

impl InvokeMode {
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Blocking),
            1 => Some(Self::Start),
            2 => Some(Self::Send),
            3 => Some(Self::Receive),
            _ => None,
        }
    }
}

/// handle attachment 的交付语义。
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferMode {
    Borrow = 0,
    Move = 1,
    Delegate = 2,
    DelegateExact = 3,
}

impl TransferMode {
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Borrow),
            1 => Some(Self::Move),
            2 => Some(Self::Delegate),
            3 => Some(Self::DelegateExact),
            _ => None,
        }
    }
}

/// BootMonotonic 上的绝对时限。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbsoluteDeadline {
    pub ticks: u64,
    pub clock_epoch: u32,
    /// 必须为 0；未来含义只能随 ABI revision 改变。
    pub reserved: u32,
}

impl AbsoluteDeadline {
    pub const fn new(ticks: u64, clock_epoch: u32) -> Self {
        Self {
            ticks,
            clock_epoch,
            reserved: 0,
        }
    }

    pub const fn is_well_formed(self) -> bool {
        self.reserved == 0
    }
}

/// 每次调用允许直接放在 `a4..a5` 的小参数数量。
pub const MAX_INLINE_WORDS: u8 = 2;
/// 每次调用 attachment 上限。
pub const MAX_HANDLE_ATTACHMENTS: u8 = 8;
/// invocation descriptor 中的额外 `u64` 参数上限。
pub const MAX_DESCRIPTOR_WORDS: u16 = 24;
/// canonical header + 16 words + 8 attachments 的最大精确窗口。
pub const MAX_INVOCATION_DESCRIPTOR_BYTES: u32 = 32 + 16 * 8 + 8 * 40;
/// Invocation descriptor carries a local ReplyHandle as delegation context.
pub const INVOCATION_DESCRIPTOR_DELEGATED: u16 = 1 << 0;
/// Own InvokeStart is admitted only while the received query named by this local Reply is live.
/// Mutually exclusive with DELEGATED; it does not inherit context or consume the Reply.
pub const INVOCATION_DESCRIPTOR_OWN_GUARD: u16 = 1 << 1;
/// Endpoint Receive is a transport operation rather than a provider operation. Operation zero is
/// reserved for its one canonical request shape.
pub const ENDPOINT_OPERATION_RECEIVE: OperationId = OperationId(0);
/// Endpoint fault receive is a kernel intrinsic, not a provider operation.
pub const ENDPOINT_OPERATION_FAULT_RECEIVE: OperationId = OperationId(0xffff_ff10);
/// Endpoint fault reply is a kernel intrinsic, not a provider operation.
pub const ENDPOINT_OPERATION_FAULT_REPLY: OperationId = OperationId(0xffff_ff11);
/// Invocation and Reply are kernel-intrinsic IPC interfaces. Their operation numbers are selected
/// by the target handle type and never enter a provider operation set.
pub const INVOCATION_OPERATION_CANCEL: OperationId = OperationId(1);
pub const INVOCATION_OPERATION_TAKE_RESULT: OperationId = OperationId(2);
pub const REPLY_OPERATION_COMMIT: OperationId = OperationId(1);
pub const REPLY_OPERATION_DESCRIBE_CALLER_SOURCE: OperationId = OperationId(2);
/// Observe actual User scope of this live Reply origin; no authority is copied from payload.
pub const REPLY_OPERATION_DESCRIBE_USER_SCOPE: OperationId = OperationId(3);
/// Exact readiness masks exposed by Endpoint/Invocation wait facets in interface revision 1.
pub const ENDPOINT_REQUEST_AVAILABLE: u32 = 1 << 0;
/// A pending, not-yet-delivered fault is available on the canonical MM Endpoint.
pub const ENDPOINT_FAULT_AVAILABLE: u32 = 1 << 1;
pub const INVOCATION_TERMINAL: u32 = 1 << 0;
/// Revision of the kernel-minted request envelope copied into the current provider AddressSpace.
pub const RECEIVED_INVOCATION_ENVELOPE_REVISION: u32 = 3;
/// Fixed prefix containing trusted call and caller identity facts.
pub const RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES: usize = 192;
/// Header + two inline words + sixteen descriptor words + eight provider-local handles.
pub const RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES: usize = RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES
    + MAX_INLINE_WORDS as usize * 8
    + MAX_DESCRIPTOR_WORDS as usize * 8
    + MAX_HANDLE_ATTACHMENTS as usize * 8;
pub const RECEIVED_INVOCATION_EXPECTS_REPLY: u16 = 1 << 0;
pub const RECEIVED_INVOCATION_DELEGATED: u16 = 1 << 1;
/// Revision of the kernel-minted terminal result copied into the current caller AddressSpace.
pub const INVOCATION_RESULT_ENVELOPE_REVISION: u32 = 1;
/// Fixed result facts plus two immutable inline result words.
pub const INVOCATION_RESULT_ENVELOPE_HEADER_BYTES: usize = 48;
/// Header plus the maximum delivered caller-local handle array.
pub const INVOCATION_RESULT_ENVELOPE_MAX_BYTES: usize =
    INVOCATION_RESULT_ENVELOPE_HEADER_BYTES + MAX_HANDLE_ATTACHMENTS as usize * 8;
/// revision 13 的单次 wait-many 目标上限。
pub const MAX_WAIT_SPECS: u8 = 16;

/// `StartPermit` 的内在 wait facet：exact StartAfter 依赖已全部 Ready，
/// PM 现在可以尝试消费该 permit。
pub const START_PERMIT_READY_COMMIT_ELIGIBLE: u32 = 1 << 0;
/// `StartPermit` 已 Commit/Abort，或其 BootGeneration 已 Unhealthy。
pub const START_PERMIT_READY_TERMINAL: u32 = 1 << 1;
pub const START_PERMIT_READY_MASK: u32 =
    START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL;

/// `cap_invoke.a1` 的位级控制字。
///
/// 低到高依次为 operation:32、mode:8、inline_count:8、attachment_count:8、
/// flags:8。revision 13 的 flags 必须为 0。
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapInvokeControl(u64);

impl CapInvokeControl {
    pub const fn new(
        operation: OperationId,
        mode: InvokeMode,
        inline_count: u8,
        attachment_count: u8,
    ) -> Option<Self> {
        if inline_count > MAX_INLINE_WORDS || attachment_count > MAX_HANDLE_ATTACHMENTS {
            return None;
        }
        Some(Self(
            operation.0 as u64
                | ((mode as u64) << 32)
                | ((inline_count as u64) << 40)
                | ((attachment_count as u64) << 48),
        ))
    }

    pub const fn from_raw(raw: u64) -> Option<Self> {
        let mode = ((raw >> 32) & 0xff) as u8;
        let inline_count = ((raw >> 40) & 0xff) as u8;
        let attachment_count = ((raw >> 48) & 0xff) as u8;
        let flags = (raw >> 56) as u8;
        if InvokeMode::from_raw(mode).is_none()
            || inline_count > MAX_INLINE_WORDS
            || attachment_count > MAX_HANDLE_ATTACHMENTS
            || flags != 0
        {
            return None;
        }
        Some(Self(raw))
    }

    pub const fn raw(self) -> u64 {
        self.0
    }

    pub const fn operation(self) -> OperationId {
        OperationId(self.0 as u32)
    }

    pub const fn mode(self) -> InvokeMode {
        match InvokeMode::from_raw(((self.0 >> 32) & 0xff) as u8) {
            Some(mode) => mode,
            None => unreachable!(),
        }
    }

    pub const fn inline_count(self) -> u8 {
        ((self.0 >> 40) & 0xff) as u8
    }

    pub const fn attachment_count(self) -> u8 {
        ((self.0 >> 48) & 0xff) as u8
    }
}

/// `wait_control` 支持的内核同步操作。
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitOperation {
    WaitMany = 0,
    AtomicWait = 1,
    AtomicWakeOne = 2,
    AtomicWakeN = 3,
    WaitOne = 4,
}

impl WaitOperation {
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::WaitMany),
            1 => Some(Self::AtomicWait),
            2 => Some(Self::AtomicWakeOne),
            3 => Some(Self::AtomicWakeN),
            4 => Some(Self::WaitOne),
            _ => None,
        }
    }
}

/// `wait_control.a0` 的位级控制字。
///
/// operation:8、spec_count:8、flags:16、reserved:32；revision 13 中 flags 与
/// reserved 都必须为 0。
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitControlWord(u64);

impl WaitControlWord {
    pub const fn new(operation: WaitOperation, spec_count: u8) -> Option<Self> {
        if spec_count > MAX_WAIT_SPECS {
            return None;
        }
        Some(Self(operation as u64 | ((spec_count as u64) << 8)))
    }

    pub const fn from_raw(raw: u64) -> Option<Self> {
        let operation = (raw & 0xff) as u8;
        let spec_count = ((raw >> 8) & 0xff) as u8;
        if WaitOperation::from_raw(operation).is_none()
            || spec_count > MAX_WAIT_SPECS
            || (raw >> 16) != 0
        {
            return None;
        }
        Some(Self(raw))
    }

    pub const fn raw(self) -> u64 {
        self.0
    }

    pub const fn operation(self) -> WaitOperation {
        match WaitOperation::from_raw((self.0 & 0xff) as u8) {
            Some(operation) => operation,
            None => unreachable!(),
        }
    }

    pub const fn spec_count(self) -> u8 {
        ((self.0 >> 8) & 0xff) as u8
    }
}

/// Pack the successful `wait_control` observation returned in `a3`.
///
/// The low half identifies the selected spec and the high half is the exact readiness level
/// observed in the same source snapshot as the returned readiness sequence.  This is a wire
/// encoding only: the level is not an authority or a promise that it is still current.
pub const fn pack_wait_observation(spec_index: u32, readiness: u32) -> u64 {
    spec_index as u64 | ((readiness as u64) << 32)
}

/// Decode the successful `wait_control.a3` observation word.
pub const fn unpack_wait_observation(raw: u64) -> (u32, u32) {
    (raw as u32, (raw >> 32) as u32)
}

/// `current_execution` 的操作。
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurrentExecutionOperation {
    Yield = 0,
    ThreadExit = 1,
    ProcessExitDeclare = 2,
    BootRootReady = 3,
    BootRootReadyFailed = 4,
    BootInstallFaultReplyKey = 5,
    PmDiscoverReclaimTarget = 6,
}

impl CurrentExecutionOperation {
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::Yield),
            1 => Some(Self::ThreadExit),
            2 => Some(Self::ProcessExitDeclare),
            3 => Some(Self::BootRootReady),
            4 => Some(Self::BootRootReadyFailed),
            5 => Some(Self::BootInstallFaultReplyKey),
            6 => Some(Self::PmDiscoverReclaimTarget),
            _ => None,
        }
    }
}

/// The inner outcome of one PM-authorized physical-slot discovery. Outer syscall failures
/// carry no cursor; HandleTableFull here means only the original grant attempt had no effect.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PmReclaimDiscoveryOutcome {
    Empty = 0,
    Target = 1,
    HandleTableFull = 2,
}

/// Successful discovery a1: two outcome bits and an optional checked next physical cursor.
/// Code zero is the original end observation; all u32 cursors use cursor+1 above the tag.
pub const fn pack_pm_reclaim_discovery_cursor(
    next: Option<u32>,
    outcome: PmReclaimDiscoveryOutcome,
) -> u64 {
    let next = match next {
        Some(cursor) => cursor as u64 + 1,
        None => 0,
    };
    (next << 2) | outcome as u64
}

pub const fn unpack_pm_reclaim_discovery_cursor(
    word: u64,
) -> Option<(Option<u32>, PmReclaimDiscoveryOutcome)> {
    let outcome = match word & 3 {
        0 => PmReclaimDiscoveryOutcome::Empty,
        1 => PmReclaimDiscoveryOutcome::Target,
        2 => PmReclaimDiscoveryOutcome::HandleTableFull,
        _ => return None,
    };
    let code = word >> 2;
    if code > u32::MAX as u64 + 1 {
        return None;
    }
    let next = if code == 0 {
        None
    } else {
        Some((code - 1) as u32)
    };
    Some((next, outcome))
}

/// Exact SystemSecret source size consumed by the one-shot fault reply-key install.
pub const BOOT_FAULT_REPLY_KEY_BYTES: usize = 32;

/// SYSTEM MM 首次 Ready 前可恢复初始化报告的 ABI 固定 stage。该值只描述最近一次
/// initialization attempt，不是 terminal lifecycle state 或 cleanup authority。
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmInitializationFailureStage {
    EntryContract = 1,
    ImportWindowDescribe = 2,
    ImportWindowVerify = 3,
    CandidateRegistryBuild = 4,
    RuntimeContract = 5,
    ReadyPrepare = 6,
}

impl MmInitializationFailureStage {
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            1 => Some(Self::EntryContract),
            2 => Some(Self::ImportWindowDescribe),
            3 => Some(Self::ImportWindowVerify),
            4 => Some(Self::CandidateRegistryBuild),
            5 => Some(Self::RuntimeContract),
            6 => Some(Self::ReadyPrepare),
            _ => None,
        }
    }
}

/// 跨 protection boundary 交付 handle 时的固定 40-byte 记录。
///
/// `operation_budget_ceiling` 属于 source handle 对应的 exact
/// `(HandleType, InterfaceRevision)` budget domain。它不是 CPU、内存或 I/O
/// 字节的通用配额；这些多维资源仍由可信 CallContext/BudgetSet 记账。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandleAttachment {
    pub handle: RawHandle,
    pub rights: u64,
    pub deadline_ticks: u64,
    pub operation_budget_ceiling: u64,
    pub deadline_epoch: u32,
    pub transfer_mode: u8,
    pub delegation_depth: u8,
    /// 必须为 0。
    pub reserved: u16,
}

impl HandleAttachment {
    pub const BYTE_LEN: usize = 40;

    pub const fn is_well_formed(self) -> bool {
        let Some(mode) = TransferMode::from_raw(self.transfer_mode) else {
            return false;
        };
        self.handle.decode().is_some()
            && self.reserved == 0
            && (!matches!(mode, TransferMode::DelegateExact)
                || (self.rights == 0
                    && self.deadline_ticks == 0
                    && self.operation_budget_ceiling == 0
                    && self.deadline_epoch == 0
                    && self.delegation_depth == 0))
    }

    pub const fn from_le_bytes(bytes: [u8; Self::BYTE_LEN]) -> Self {
        Self {
            handle: RawHandle::from_raw_unchecked(u64::from_le_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ])),
            rights: u64::from_le_bytes([
                bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14],
                bytes[15],
            ]),
            deadline_ticks: u64::from_le_bytes([
                bytes[16], bytes[17], bytes[18], bytes[19], bytes[20], bytes[21], bytes[22],
                bytes[23],
            ]),
            operation_budget_ceiling: u64::from_le_bytes([
                bytes[24], bytes[25], bytes[26], bytes[27], bytes[28], bytes[29], bytes[30],
                bytes[31],
            ]),
            deadline_epoch: u32::from_le_bytes([bytes[32], bytes[33], bytes[34], bytes[35]]),
            transfer_mode: bytes[36],
            delegation_depth: bytes[37],
            reserved: u16::from_le_bytes([bytes[38], bytes[39]]),
        }
    }

    pub const fn to_le_bytes(self) -> [u8; Self::BYTE_LEN] {
        let handle = self.handle.raw().to_le_bytes();
        let rights = self.rights.to_le_bytes();
        let deadline = self.deadline_ticks.to_le_bytes();
        let budget = self.operation_budget_ceiling.to_le_bytes();
        let epoch = self.deadline_epoch.to_le_bytes();
        let reserved = self.reserved.to_le_bytes();
        [
            handle[0],
            handle[1],
            handle[2],
            handle[3],
            handle[4],
            handle[5],
            handle[6],
            handle[7],
            rights[0],
            rights[1],
            rights[2],
            rights[3],
            rights[4],
            rights[5],
            rights[6],
            rights[7],
            deadline[0],
            deadline[1],
            deadline[2],
            deadline[3],
            deadline[4],
            deadline[5],
            deadline[6],
            deadline[7],
            budget[0],
            budget[1],
            budget[2],
            budget[3],
            budget[4],
            budget[5],
            budget[6],
            budget[7],
            epoch[0],
            epoch[1],
            epoch[2],
            epoch[3],
            self.transfer_mode,
            self.delegation_depth,
            reserved[0],
            reserved[1],
        ]
    }
}

/// `Restrict`/`Duplicate` 通过 `a6: BufferHandle` 提交的 exact 32-byte 收窄要求。
///
/// 这不是 [`InvocationDescriptorHeader`]，也不带可变长 payload。内核必须要求
/// BufferHandle 的授权窗口恰好覆盖一个本结构，不能把尾随字节解释为扩展。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GrantRestriction {
    pub rights: u64,
    pub deadline_ticks: u64,
    pub operation_budget_ceiling: u64,
    pub deadline_epoch: u32,
    pub delegation_depth: u8,
    /// revision 13 必须全部为 0。
    pub reserved: [u8; 3],
}

impl GrantRestriction {
    pub const BYTE_LEN: usize = 32;

    pub const fn is_well_formed(self) -> bool {
        self.reserved[0] == 0 && self.reserved[1] == 0 && self.reserved[2] == 0
    }

    /// 从 ABI 规定的小端线级记录解码；保留位合法性由调用方随后检查。
    pub const fn from_le_bytes(bytes: [u8; Self::BYTE_LEN]) -> Self {
        Self {
            rights: u64::from_le_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]),
            deadline_ticks: u64::from_le_bytes([
                bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14],
                bytes[15],
            ]),
            operation_budget_ceiling: u64::from_le_bytes([
                bytes[16], bytes[17], bytes[18], bytes[19], bytes[20], bytes[21], bytes[22],
                bytes[23],
            ]),
            deadline_epoch: u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]),
            delegation_depth: bytes[28],
            reserved: [bytes[29], bytes[30], bytes[31]],
        }
    }

    pub const fn to_le_bytes(self) -> [u8; Self::BYTE_LEN] {
        let rights = self.rights.to_le_bytes();
        let deadline_ticks = self.deadline_ticks.to_le_bytes();
        let operation_budget_ceiling = self.operation_budget_ceiling.to_le_bytes();
        let deadline_epoch = self.deadline_epoch.to_le_bytes();
        [
            rights[0],
            rights[1],
            rights[2],
            rights[3],
            rights[4],
            rights[5],
            rights[6],
            rights[7],
            deadline_ticks[0],
            deadline_ticks[1],
            deadline_ticks[2],
            deadline_ticks[3],
            deadline_ticks[4],
            deadline_ticks[5],
            deadline_ticks[6],
            deadline_ticks[7],
            operation_budget_ceiling[0],
            operation_budget_ceiling[1],
            operation_budget_ceiling[2],
            operation_budget_ceiling[3],
            operation_budget_ceiling[4],
            operation_budget_ceiling[5],
            operation_budget_ceiling[6],
            operation_budget_ceiling[7],
            deadline_epoch[0],
            deadline_epoch[1],
            deadline_epoch[2],
            deadline_epoch[3],
            self.delegation_depth,
            self.reserved[0],
            self.reserved[1],
            self.reserved[2],
        ]
    }
}

/// `a6: BufferHandle` 指向的 invocation descriptor 头。
///
/// 可变区由 `u64` 参数数组和 [`HandleAttachment`] 数组组成；offset 必须相对
/// descriptor 起点、自然对齐、互不重叠，且全部落在 `total_bytes` 内。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationDescriptorHeader {
    pub abi_revision: u32,
    pub header_bytes: u16,
    /// Zero, [`INVOCATION_DESCRIPTOR_DELEGATED`] or [`INVOCATION_DESCRIPTOR_OWN_GUARD`].
    pub flags: u16,
    pub word_count: u16,
    pub attachment_count: u16,
    pub words_offset: u32,
    pub attachments_offset: u32,
    pub total_bytes: u32,
    /// Either context flag names a little-endian local ReplyHandle; zero flags requires zero.
    pub context_handle_low: u32,
    pub context_handle_high: u32,
}

impl InvocationDescriptorHeader {
    pub const BYTE_LEN: usize = 32;

    pub const fn has_valid_fixed_fields(self) -> bool {
        let context = self.context_handle_raw();
        let context_is_valid = if self.flags == 0 {
            context == 0
        } else if self.flags == INVOCATION_DESCRIPTOR_DELEGATED
            || self.flags == INVOCATION_DESCRIPTOR_OWN_GUARD
        {
            match RawHandle::from_raw_unchecked(context).decode() {
                Some(parts) => parts.kind as u16 == HandleType::Reply as u16,
                None => false,
            }
        } else {
            false
        };
        self.abi_revision == KERNEL_ABI_REVISION
            && self.header_bytes as usize == size_of::<Self>()
            && context_is_valid
            && self.word_count <= MAX_DESCRIPTOR_WORDS
            && self.attachment_count <= MAX_HANDLE_ATTACHMENTS as u16
            && self.total_bytes >= self.header_bytes as u32
            && self.total_bytes <= MAX_INVOCATION_DESCRIPTOR_BYTES
    }

    pub const fn delegation_parent(self) -> Option<RawHandle> {
        if self.flags == INVOCATION_DESCRIPTOR_DELEGATED {
            Some(RawHandle::from_raw_unchecked(self.context_handle_raw()))
        } else {
            None
        }
    }

    pub const fn own_guard(self) -> Option<RawHandle> {
        if self.flags == INVOCATION_DESCRIPTOR_OWN_GUARD {
            Some(RawHandle::from_raw_unchecked(self.context_handle_raw()))
        } else {
            None
        }
    }

    const fn context_handle_raw(self) -> u64 {
        self.context_handle_low as u64 | ((self.context_handle_high as u64) << 32)
    }

    pub const fn from_le_bytes(bytes: [u8; Self::BYTE_LEN]) -> Self {
        Self {
            abi_revision: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            header_bytes: u16::from_le_bytes([bytes[4], bytes[5]]),
            flags: u16::from_le_bytes([bytes[6], bytes[7]]),
            word_count: u16::from_le_bytes([bytes[8], bytes[9]]),
            attachment_count: u16::from_le_bytes([bytes[10], bytes[11]]),
            words_offset: u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
            attachments_offset: u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]),
            total_bytes: u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]),
            context_handle_low: u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]),
            context_handle_high: u32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]),
        }
    }

    pub const fn to_le_bytes(self) -> [u8; Self::BYTE_LEN] {
        let revision = self.abi_revision.to_le_bytes();
        let header = self.header_bytes.to_le_bytes();
        let flags = self.flags.to_le_bytes();
        let words = self.word_count.to_le_bytes();
        let attachments = self.attachment_count.to_le_bytes();
        let words_offset = self.words_offset.to_le_bytes();
        let attachments_offset = self.attachments_offset.to_le_bytes();
        let total = self.total_bytes.to_le_bytes();
        let context_handle_low = self.context_handle_low.to_le_bytes();
        let context_handle_high = self.context_handle_high.to_le_bytes();
        [
            revision[0],
            revision[1],
            revision[2],
            revision[3],
            header[0],
            header[1],
            flags[0],
            flags[1],
            words[0],
            words[1],
            attachments[0],
            attachments[1],
            words_offset[0],
            words_offset[1],
            words_offset[2],
            words_offset[3],
            attachments_offset[0],
            attachments_offset[1],
            attachments_offset[2],
            attachments_offset[3],
            total[0],
            total[1],
            total[2],
            total[3],
            context_handle_low[0],
            context_handle_low[1],
            context_handle_low[2],
            context_handle_low[3],
            context_handle_high[0],
            context_handle_high[1],
            context_handle_high[2],
            context_handle_high[3],
        ]
    }
}

pub const EXACT_DELEGATE_DESCRIPTOR_BYTES: usize =
    InvocationDescriptorHeader::BYTE_LEN + HandleAttachment::BYTE_LEN;

/// Encode the canonical one-attachment descriptor for `DelegateExact`.
///
/// The source handle is the only caller-provided fact. All grant restriction fields stay zero so
/// a provider cannot accidentally duplicate or widen policy-owned source bounds.
pub fn encode_exact_delegate_descriptor(
    source: RawHandle,
) -> Option<[u8; EXACT_DELEGATE_DESCRIPTOR_BYTES]> {
    encode_single_result_descriptor(source, TransferMode::DelegateExact)
}

/// Move the Source factory's sole published lease with its original grant unchanged.
pub fn encode_source_move_descriptor(source: RawHandle) -> Option<[u8; EXACT_DELEGATE_DESCRIPTOR_BYTES]> {
    if source.decode()?.kind != HandleType::Source { return None; }
    encode_single_result_descriptor(source, TransferMode::Move)
}

fn encode_single_result_descriptor(source: RawHandle, mode: TransferMode) -> Option<[u8; EXACT_DELEGATE_DESCRIPTOR_BYTES]> {
    source.decode()?;
    let header = InvocationDescriptorHeader {
        abi_revision: KERNEL_ABI_REVISION,
        header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
        flags: 0,
        word_count: 0,
        attachment_count: 1,
        words_offset: 0,
        attachments_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
        total_bytes: EXACT_DELEGATE_DESCRIPTOR_BYTES as u32,
        context_handle_low: 0,
        context_handle_high: 0,
    };
    let attachment = HandleAttachment {
        handle: source,
        rights: 0,
        deadline_ticks: 0,
        operation_budget_ceiling: 0,
        deadline_epoch: 0,
        transfer_mode: mode as u8,
        delegation_depth: 0,
        reserved: 0,
    };
    let mut bytes = [0u8; EXACT_DELEGATE_DESCRIPTOR_BYTES];
    bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
    bytes[InvocationDescriptorHeader::BYTE_LEN..].copy_from_slice(&attachment.to_le_bytes());
    Some(bytes)
}

/// Subject and issuer tags carried only as kernel-minted Receive observations. They are not
/// capabilities and never authorize an operation when copied back in a later request.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceivedSubjectKind {
    User = 0,
    BootRoot = 1,
    System = 2,
}

impl ReceivedSubjectKind {
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::User),
            1 => Some(Self::BootRoot),
            2 => Some(Self::System),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceivedIssuerKind {
    Assembler = 0,
    BootServiceSet = 1,
}

impl ReceivedIssuerKind {
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Assembler),
            1 => Some(Self::BootServiceSet),
            _ => None,
        }
    }
}

/// Canonical 56-byte projection of one sealed caller identity. `process_slot/generation` identify
/// a kernel-observed Process object generation, not a RawHandle in either process table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceivedCallerIdentity {
    pub process_slot: u32,
    pub process_generation: u32,
    pub subject_kind: ReceivedSubjectKind,
    pub issuer_kind: ReceivedIssuerKind,
    /// Exact nonzero WorkspaceGeneration, never inferred from workspace or payload.
    pub workspace_generation: u32,
    /// UserId for User; BootGenerationId for BootRoot; AssemblyRevision for System.
    pub subject_primary: u64,
    /// Zero for User; RootRoleId for BootRoot; exact PackageInstanceId for System.
    pub subject_role: u64,
    pub workspace_id: u64,
    pub package_instance_id: u64,
    /// AssemblyRevision for Assembler; BootGenerationId for BootServiceSet.
    pub issuer_revision: u64,
}

impl ReceivedCallerIdentity {
    pub const BYTE_LEN: usize = 56;

    pub const fn is_well_formed(self) -> bool {
        if self.process_generation == 0
            || self.workspace_generation == 0
            || self.subject_primary == 0
            || self.workspace_id == 0
            || self.package_instance_id == 0
            || self.issuer_revision == 0
        {
            return false;
        }
        match (self.subject_kind, self.issuer_kind) {
            (ReceivedSubjectKind::User, ReceivedIssuerKind::Assembler) => self.subject_role == 0,
            (ReceivedSubjectKind::BootRoot, ReceivedIssuerKind::BootServiceSet) => {
                self.subject_role != 0 && self.subject_primary == self.issuer_revision
            }
            (ReceivedSubjectKind::System, ReceivedIssuerKind::Assembler) => {
                self.subject_primary == self.issuer_revision
                    && self.subject_role == self.package_instance_id
            }
            _ => false,
        }
    }

    pub const fn from_le_bytes(bytes: [u8; Self::BYTE_LEN]) -> Option<Self> {
        let subject_kind = match ReceivedSubjectKind::from_raw(bytes[8]) {
            Some(kind) => kind,
            None => return None,
        };
        let issuer_kind = match ReceivedIssuerKind::from_raw(bytes[9]) {
            Some(kind) => kind,
            None => return None,
        };
        if bytes[10] != 0 || bytes[11] != 0 {
            return None;
        }
        let identity = Self {
            process_slot: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            process_generation: u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            subject_kind,
            issuer_kind,
            workspace_generation: u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
            subject_primary: u64::from_le_bytes([
                bytes[16], bytes[17], bytes[18], bytes[19], bytes[20], bytes[21], bytes[22],
                bytes[23],
            ]),
            subject_role: u64::from_le_bytes([
                bytes[24], bytes[25], bytes[26], bytes[27], bytes[28], bytes[29], bytes[30],
                bytes[31],
            ]),
            workspace_id: u64::from_le_bytes([
                bytes[32], bytes[33], bytes[34], bytes[35], bytes[36], bytes[37], bytes[38],
                bytes[39],
            ]),
            package_instance_id: u64::from_le_bytes([
                bytes[40], bytes[41], bytes[42], bytes[43], bytes[44], bytes[45], bytes[46],
                bytes[47],
            ]),
            issuer_revision: u64::from_le_bytes([
                bytes[48], bytes[49], bytes[50], bytes[51], bytes[52], bytes[53], bytes[54],
                bytes[55],
            ]),
        };
        if identity.is_well_formed() {
            Some(identity)
        } else {
            None
        }
    }

    pub const fn to_le_bytes(self) -> [u8; Self::BYTE_LEN] {
        let process_slot = self.process_slot.to_le_bytes();
        let process_generation = self.process_generation.to_le_bytes();
        let subject_primary = self.subject_primary.to_le_bytes();
        let subject_role = self.subject_role.to_le_bytes();
        let workspace_id = self.workspace_id.to_le_bytes();
        let package_instance_id = self.package_instance_id.to_le_bytes();
        let issuer_revision = self.issuer_revision.to_le_bytes();
        [
            process_slot[0],
            process_slot[1],
            process_slot[2],
            process_slot[3],
            process_generation[0],
            process_generation[1],
            process_generation[2],
            process_generation[3],
            self.subject_kind as u8,
            self.issuer_kind as u8,
            0,
            0,
            self.workspace_generation.to_le_bytes()[0],
            self.workspace_generation.to_le_bytes()[1],
            self.workspace_generation.to_le_bytes()[2],
            self.workspace_generation.to_le_bytes()[3],
            subject_primary[0],
            subject_primary[1],
            subject_primary[2],
            subject_primary[3],
            subject_primary[4],
            subject_primary[5],
            subject_primary[6],
            subject_primary[7],
            subject_role[0],
            subject_role[1],
            subject_role[2],
            subject_role[3],
            subject_role[4],
            subject_role[5],
            subject_role[6],
            subject_role[7],
            workspace_id[0],
            workspace_id[1],
            workspace_id[2],
            workspace_id[3],
            workspace_id[4],
            workspace_id[5],
            workspace_id[6],
            workspace_id[7],
            package_instance_id[0],
            package_instance_id[1],
            package_instance_id[2],
            package_instance_id[3],
            package_instance_id[4],
            package_instance_id[5],
            package_instance_id[6],
            package_instance_id[7],
            issuer_revision[0],
            issuer_revision[1],
            issuer_revision[2],
            issuer_revision[3],
            issuer_revision[4],
            issuer_revision[5],
            issuer_revision[6],
            issuer_revision[7],
        ]
    }
}

/// Owned, authority-free representation of the exact bytes delivered by Endpoint Receive.
/// Provider-local attachment handles are observations of already-published table entries; replaying
/// these bytes never recreates an entry or a caller identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceivedInvocationEnvelope {
    pub expects_reply: bool,
    pub delegated: bool,
    pub interface_revision: u32,
    pub operation: OperationId,
    pub inline_count: u8,
    pub descriptor_word_count: u8,
    pub attachment_count: u8,
    pub delegation_depth: u8,
    pub deadline: AbsoluteDeadline,
    pub call_slot: u32,
    pub call_generation: u32,
    pub audit_trace_epoch: u32,
    pub audit_trace_sequence: u64,
    /// Exact received Endpoint ObjectRef; this is not a provider-local handle.
    pub endpoint_slot: u32,
    pub endpoint_generation: u32,
    pub endpoint_epoch: u64,
    pub origin: ReceivedCallerIdentity,
    pub current_sender: ReceivedCallerIdentity,
    pub inline_words: [u64; MAX_INLINE_WORDS as usize],
    pub descriptor_words: [u64; MAX_DESCRIPTOR_WORDS as usize],
    pub attachments: [RawHandle; MAX_HANDLE_ATTACHMENTS as usize],
}

impl ReceivedInvocationEnvelope {
    pub fn encoded_len(&self) -> Option<usize> {
        if !self.is_well_formed() {
            return None;
        }
        Some(
            RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES
                + self.inline_count as usize * 8
                + self.descriptor_word_count as usize * 8
                + self.attachment_count as usize * 8,
        )
    }

    pub fn is_well_formed(&self) -> bool {
        let structurally_valid = self.interface_revision != 0
            && self.inline_count <= MAX_INLINE_WORDS
            && self.descriptor_word_count as u16 <= MAX_DESCRIPTOR_WORDS
            && self.attachment_count <= MAX_HANDLE_ATTACHMENTS
            && self.call_generation != 0
            && self.endpoint_generation != 0
            && self.endpoint_epoch != 0
            && self.audit_trace_epoch != 0
            && self.audit_trace_sequence != 0
            && self.deadline.clock_epoch != 0
            && self.deadline.is_well_formed()
            && self.delegated == (self.delegation_depth != 0)
            && self.origin.is_well_formed()
            && self.current_sender.is_well_formed()
            && self.inline_words[self.inline_count as usize..]
                .iter()
                .all(|word| *word == 0)
            && self.descriptor_words[self.descriptor_word_count as usize..]
                .iter()
                .all(|word| *word == 0)
            && self.attachments[self.attachment_count as usize..]
                .iter()
                .all(|handle| *handle == RawHandle::INVALID)
            && self.attachments[..self.attachment_count as usize]
                .iter()
                .all(|handle| handle.decode().is_some());
        if !structurally_valid {
            return false;
        }
        for left in 0..self.attachment_count as usize {
            for right in left + 1..self.attachment_count as usize {
                if self.attachments[left] == self.attachments[right] {
                    return false;
                }
            }
        }
        true
    }

    /// 服务端 decode 前导：良构 + 期待回复 + 非委托 + origin==current_sender + 接口 revision 匹配。
    pub fn service_request(&self, revision: u32) -> bool {
        self.is_well_formed()
            && self.expects_reply
            && !self.delegated
            && self.origin == self.current_sender
            && self.interface_revision == revision
    }

    pub fn encode(&self, output: &mut [u8]) -> Result<usize, KernelStatus> {
        let total = self.encoded_len().ok_or(KernelStatus::InvalidDescriptor)?;
        if output.len() < total {
            return Err(KernelStatus::InvalidUserBuffer);
        }
        output[..total].fill(0);
        output[0..4].copy_from_slice(&RECEIVED_INVOCATION_ENVELOPE_REVISION.to_le_bytes());
        output[4..6]
            .copy_from_slice(&(RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u16).to_le_bytes());
        let mut flags = 0u16;
        if self.expects_reply {
            flags |= RECEIVED_INVOCATION_EXPECTS_REPLY;
        }
        if self.delegated {
            flags |= RECEIVED_INVOCATION_DELEGATED;
        }
        output[6..8].copy_from_slice(&flags.to_le_bytes());
        output[8..12].copy_from_slice(&(total as u32).to_le_bytes());
        output[12..16].copy_from_slice(&self.interface_revision.to_le_bytes());
        output[16..20].copy_from_slice(&self.operation.0.to_le_bytes());
        output[20] = self.inline_count;
        output[21] = self.descriptor_word_count;
        output[22] = self.attachment_count;
        output[23] = self.delegation_depth;
        output[28..32].copy_from_slice(&self.deadline.clock_epoch.to_le_bytes());
        output[32..40].copy_from_slice(&self.deadline.ticks.to_le_bytes());
        output[40..44].copy_from_slice(&self.call_slot.to_le_bytes());
        output[44..48].copy_from_slice(&self.call_generation.to_le_bytes());
        output[48..52].copy_from_slice(&self.audit_trace_epoch.to_le_bytes());
        output[56..64].copy_from_slice(&self.audit_trace_sequence.to_le_bytes());
        output[64..68].copy_from_slice(&self.endpoint_slot.to_le_bytes());
        output[68..72].copy_from_slice(&self.endpoint_generation.to_le_bytes());
        output[72..80].copy_from_slice(&self.endpoint_epoch.to_le_bytes());
        output[80..136].copy_from_slice(&self.origin.to_le_bytes());
        output[136..192].copy_from_slice(&self.current_sender.to_le_bytes());
        let mut cursor = RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES;
        for word in &self.inline_words[..self.inline_count as usize] {
            output[cursor..cursor + 8].copy_from_slice(&word.to_le_bytes());
            cursor += 8;
        }
        for word in &self.descriptor_words[..self.descriptor_word_count as usize] {
            output[cursor..cursor + 8].copy_from_slice(&word.to_le_bytes());
            cursor += 8;
        }
        for handle in &self.attachments[..self.attachment_count as usize] {
            output[cursor..cursor + 8].copy_from_slice(&handle.raw().to_le_bytes());
            cursor += 8;
        }
        debug_assert_eq!(cursor, total);
        Ok(total)
    }

    pub fn decode(input: &[u8]) -> Result<Self, KernelStatus> {
        if input.len() < RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES
            || input.len() > RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let u16_at = |offset: usize| u16::from_le_bytes([input[offset], input[offset + 1]]);
        let u32_at = |offset: usize| {
            u32::from_le_bytes([
                input[offset],
                input[offset + 1],
                input[offset + 2],
                input[offset + 3],
            ])
        };
        let u64_at = |offset: usize| {
            u64::from_le_bytes([
                input[offset],
                input[offset + 1],
                input[offset + 2],
                input[offset + 3],
                input[offset + 4],
                input[offset + 5],
                input[offset + 6],
                input[offset + 7],
            ])
        };
        if u32_at(0) != RECEIVED_INVOCATION_ENVELOPE_REVISION
            || u16_at(4) as usize != RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES
            || u32_at(24) != 0
            || u32_at(52) != 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let flags = u16_at(6);
        if flags & !(RECEIVED_INVOCATION_EXPECTS_REPLY | RECEIVED_INVOCATION_DELEGATED) != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let total = u32_at(8) as usize;
        if total != input.len() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let inline_count = input[20];
        let descriptor_word_count = input[21];
        let attachment_count = input[22];
        let expected = RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES
            .checked_add(inline_count as usize * 8)
            .and_then(|value| value.checked_add(descriptor_word_count as usize * 8))
            .and_then(|value| value.checked_add(attachment_count as usize * 8))
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if expected != total
            || inline_count > MAX_INLINE_WORDS
            || descriptor_word_count as u16 > MAX_DESCRIPTOR_WORDS
            || attachment_count > MAX_HANDLE_ATTACHMENTS
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut origin_bytes = [0u8; ReceivedCallerIdentity::BYTE_LEN];
        origin_bytes.copy_from_slice(&input[80..136]);
        let mut sender_bytes = [0u8; ReceivedCallerIdentity::BYTE_LEN];
        sender_bytes.copy_from_slice(&input[136..192]);
        let origin = ReceivedCallerIdentity::from_le_bytes(origin_bytes)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let current_sender = ReceivedCallerIdentity::from_le_bytes(sender_bytes)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let mut inline_words = [0u64; MAX_INLINE_WORDS as usize];
        let mut descriptor_words = [0u64; MAX_DESCRIPTOR_WORDS as usize];
        let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
        let mut cursor = RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES;
        for word in &mut inline_words[..inline_count as usize] {
            *word = u64_at(cursor);
            cursor += 8;
        }
        for word in &mut descriptor_words[..descriptor_word_count as usize] {
            *word = u64_at(cursor);
            cursor += 8;
        }
        for handle in &mut attachments[..attachment_count as usize] {
            *handle = RawHandle::from_raw_unchecked(u64_at(cursor));
            cursor += 8;
        }
        let envelope = Self {
            expects_reply: flags & RECEIVED_INVOCATION_EXPECTS_REPLY != 0,
            delegated: flags & RECEIVED_INVOCATION_DELEGATED != 0,
            interface_revision: u32_at(12),
            operation: OperationId(u32_at(16)),
            inline_count,
            descriptor_word_count,
            attachment_count,
            delegation_depth: input[23],
            deadline: AbsoluteDeadline::new(u64_at(32), u32_at(28)),
            call_slot: u32_at(40),
            call_generation: u32_at(44),
            audit_trace_epoch: u32_at(48),
            audit_trace_sequence: u64_at(56),
            endpoint_slot: u32_at(64),
            endpoint_generation: u32_at(68),
            endpoint_epoch: u64_at(72),
            origin,
            current_sender,
            inline_words,
            descriptor_words,
            attachments,
        };
        if !envelope.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(envelope)
    }
}

/// Authority-free terminal result copied out by `Invocation::TakeResult`.
///
/// `result_attachment_count` is the immutable count published with the terminal Invocation fact.
/// `delivered_attachment_count` is the exact number of caller-local handles installed by this
/// one-shot TakeResult. A failed child-grant delivery preserves the former, reports a distinct
/// `delivery_status`, and publishes no handles. Replaying these bytes cannot recreate either the
/// Invocation consume right or a HandleTable entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationResultEnvelope {
    pub transport_status: KernelStatus,
    pub provider_status: u32,
    pub delivery_status: KernelStatus,
    pub result_attachment_count: u8,
    pub delivered_attachment_count: u8,
    pub inline_words: [u64; MAX_INLINE_WORDS as usize],
    pub attachments: [RawHandle; MAX_HANDLE_ATTACHMENTS as usize],
}

impl InvocationResultEnvelope {
    pub fn encoded_len(&self) -> Option<usize> {
        if !self.is_well_formed() {
            return None;
        }
        Some(INVOCATION_RESULT_ENVELOPE_HEADER_BYTES + self.delivered_attachment_count as usize * 8)
    }

    pub fn is_well_formed(&self) -> bool {
        if self.result_attachment_count > MAX_HANDLE_ATTACHMENTS
            || self.delivered_attachment_count > self.result_attachment_count
            || matches!(
                self.transport_status,
                KernelStatus::WouldBlock | KernelStatus::AlreadyCompleted
            )
            || (self.transport_status != KernelStatus::Success
                && (self.provider_status != 0
                    || self.inline_words != [0; MAX_INLINE_WORDS as usize]
                    || self.result_attachment_count != 0))
            || (self.delivery_status == KernelStatus::Success
                && self.delivered_attachment_count != self.result_attachment_count)
            || (self.delivery_status != KernelStatus::Success
                && (self.result_attachment_count == 0 || self.delivered_attachment_count != 0))
            || self.attachments[self.delivered_attachment_count as usize..]
                .iter()
                .any(|handle| *handle != RawHandle::INVALID)
            || self.attachments[..self.delivered_attachment_count as usize]
                .iter()
                .any(|handle| handle.decode().is_none())
        {
            return false;
        }
        for left in 0..self.delivered_attachment_count as usize {
            for right in left + 1..self.delivered_attachment_count as usize {
                if self.attachments[left] == self.attachments[right] {
                    return false;
                }
            }
        }
        true
    }

    pub fn encode(&self, output: &mut [u8]) -> Result<usize, KernelStatus> {
        let total = self.encoded_len().ok_or(KernelStatus::InvalidDescriptor)?;
        if output.len() < total {
            return Err(KernelStatus::InvalidUserBuffer);
        }
        output[..total].fill(0);
        output[0..4].copy_from_slice(&INVOCATION_RESULT_ENVELOPE_REVISION.to_le_bytes());
        output[4..6]
            .copy_from_slice(&(INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u16).to_le_bytes());
        output[8..12].copy_from_slice(&(total as u32).to_le_bytes());
        output[12..16].copy_from_slice(&(self.transport_status as u32).to_le_bytes());
        output[16..20].copy_from_slice(&self.provider_status.to_le_bytes());
        output[20..24].copy_from_slice(&(self.delivery_status as u32).to_le_bytes());
        output[24] = self.result_attachment_count;
        output[25] = self.delivered_attachment_count;
        output[32..40].copy_from_slice(&self.inline_words[0].to_le_bytes());
        output[40..48].copy_from_slice(&self.inline_words[1].to_le_bytes());
        let mut cursor = INVOCATION_RESULT_ENVELOPE_HEADER_BYTES;
        for handle in &self.attachments[..self.delivered_attachment_count as usize] {
            output[cursor..cursor + 8].copy_from_slice(&handle.raw().to_le_bytes());
            cursor += 8;
        }
        debug_assert_eq!(cursor, total);
        Ok(total)
    }

    pub fn decode(input: &[u8]) -> Result<Self, KernelStatus> {
        if input.len() < INVOCATION_RESULT_ENVELOPE_HEADER_BYTES
            || input.len() > INVOCATION_RESULT_ENVELOPE_MAX_BYTES
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let u16_at = |offset: usize| u16::from_le_bytes([input[offset], input[offset + 1]]);
        let u32_at = |offset: usize| {
            u32::from_le_bytes([
                input[offset],
                input[offset + 1],
                input[offset + 2],
                input[offset + 3],
            ])
        };
        let u64_at = |offset: usize| {
            u64::from_le_bytes([
                input[offset],
                input[offset + 1],
                input[offset + 2],
                input[offset + 3],
                input[offset + 4],
                input[offset + 5],
                input[offset + 6],
                input[offset + 7],
            ])
        };
        if u32_at(0) != INVOCATION_RESULT_ENVELOPE_REVISION
            || u16_at(4) as usize != INVOCATION_RESULT_ENVELOPE_HEADER_BYTES
            || u16_at(6) != 0
            || u32_at(8) as usize != input.len()
            || u16_at(26) != 0
            || u32_at(28) != 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let transport_status =
            KernelStatus::from_raw(u32_at(12) as u64).ok_or(KernelStatus::InvalidDescriptor)?;
        let delivery_status =
            KernelStatus::from_raw(u32_at(20) as u64).ok_or(KernelStatus::InvalidDescriptor)?;
        let result_attachment_count = input[24];
        let delivered_attachment_count = input[25];
        let expected = INVOCATION_RESULT_ENVELOPE_HEADER_BYTES
            .checked_add(delivered_attachment_count as usize * 8)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if expected != input.len() || delivered_attachment_count > MAX_HANDLE_ATTACHMENTS {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
        let mut cursor = INVOCATION_RESULT_ENVELOPE_HEADER_BYTES;
        for handle in &mut attachments[..delivered_attachment_count as usize] {
            *handle = RawHandle::from_raw_unchecked(u64_at(cursor));
            cursor += 8;
        }
        let envelope = Self {
            transport_status,
            provider_status: u32_at(16),
            delivery_status,
            result_attachment_count,
            delivered_attachment_count,
            inline_words: [u64_at(32), u64_at(40)],
            attachments,
        };
        if !envelope.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(envelope)
    }
}

/// wait-many 中的固定 32-byte 目标记录。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitSpec {
    pub target: RawHandle,
    pub interests: u32,
    /// revision 13 必须为 0。
    pub flags: u32,
    pub expected: u64,
    pub user_key: u64,
}

impl WaitSpec {
    pub const BYTE_LEN: usize = 32;

    pub const fn is_well_formed(self) -> bool {
        self.target.decode().is_some() && self.flags == 0
    }

    /// 从 ABI 规定的小端记录解码。target/type 与 flags 的合法性由调用方在
    /// 产生任何 registration 前统一检查。
    pub const fn from_le_bytes(bytes: [u8; Self::BYTE_LEN]) -> Self {
        Self {
            target: RawHandle::from_raw_unchecked(u64::from_le_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ])),
            interests: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            flags: u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
            expected: u64::from_le_bytes([
                bytes[16], bytes[17], bytes[18], bytes[19], bytes[20], bytes[21], bytes[22],
                bytes[23],
            ]),
            user_key: u64::from_le_bytes([
                bytes[24], bytes[25], bytes[26], bytes[27], bytes[28], bytes[29], bytes[30],
                bytes[31],
            ]),
        }
    }

    pub const fn to_le_bytes(self) -> [u8; Self::BYTE_LEN] {
        let target = self.target.raw().to_le_bytes();
        let interests = self.interests.to_le_bytes();
        let flags = self.flags.to_le_bytes();
        let expected = self.expected.to_le_bytes();
        let user_key = self.user_key.to_le_bytes();
        [
            target[0],
            target[1],
            target[2],
            target[3],
            target[4],
            target[5],
            target[6],
            target[7],
            interests[0],
            interests[1],
            interests[2],
            interests[3],
            flags[0],
            flags[1],
            flags[2],
            flags[3],
            expected[0],
            expected[1],
            expected[2],
            expected[3],
            expected[4],
            expected[5],
            expected[6],
            expected[7],
            user_key[0],
            user_key[1],
            user_key[2],
            user_key[3],
            user_key[4],
            user_key[5],
            user_key[6],
            user_key[7],
        ]
    }
}

/// trap 入口看到的 `a0..a6`。`a7` 单独携带 [`KernelCall`]。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrapRequestWords {
    pub words: [u64; 7],
}

/// 可返回的 `a0..a3`；`a4..a7` 和其余通用寄存器必须保持不变。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrapResultWords {
    pub words: [u64; 4],
}

/// 已通过寄存器级保留位与基本类型校验的 `cap_invoke` 请求。
/// handle table rights、object generation 与 interface schema 仍由 dispatcher 校验。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapInvokeRequest {
    pub target: RawHandle,
    pub control: CapInvokeControl,
    pub deadline: AbsoluteDeadline,
    pub inline_words: [u64; MAX_INLINE_WORDS as usize],
    /// `RawHandle::INVALID` 表示没有 descriptor。
    pub descriptor: RawHandle,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtomicWidth {
    U32 = 4,
    U64 = 8,
}

impl AtomicWidth {
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            4 => Some(Self::U32),
            8 => Some(Self::U64),
            _ => None,
        }
    }
}

/// 已通过 wire 校验的 wait 参数。这里的 local VA 只允许被 wait core 立即解析，
/// 不能保存为 capability 或跨 Process 传递。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitArguments {
    Many {
        spec_count: u8,
        spec_buffer: RawHandle,
    },
    /// Canonical one-handle fast path. `user_key` and `spec_index` are both implicitly zero.
    One {
        target: RawHandle,
        interests: u32,
        expected: u64,
    },
    AtomicWait {
        local_va: u64,
        expected: u64,
        width: AtomicWidth,
    },
    AtomicWake {
        local_va: u64,
        maximum_count: u64,
        width: AtomicWidth,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitControlRequest {
    pub control: WaitControlWord,
    pub deadline: AbsoluteDeadline,
    pub arguments: WaitArguments,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurrentExecutionRequest {
    Yield,
    ThreadExit {
        status: u32,
    },
    ProcessExitDeclare {
        status: u32,
        requested_reason: u32,
    },
    /// BootRoot 对当前执行身份声明接口已初始化。调用方只能提供 contract digest；
    /// generation/root/process/start sequence 与 MM/ordinary 分类必须由内核从
    /// current Live `StartFact` 和 Active BootGeneration 派生。ordinary root 进入
    /// 普通 Ready gate；SYSTEM MM 必须进入联合 memory-handoff gate，已提交的 MM
    /// 只允许经同一路由观察原结果，绝不能 fallback 到普通 gate。
    BootRootReady {
        ready_contract_digest: [u8; 32],
    },
    /// Report that the current BootRoot could not publish its interface contract. `mm_stage=None`
    /// is the ordinary/PM terminal form; `Some` is the exact MM nonterminal initialization form.
    /// The production router derives the sealed root kind and rejects a form/kind mismatch.
    BootRootReadyFailed {
        status: u32,
        mm_stage: Option<MmInitializationFailureStage>,
        failure_digest: [u8; 32],
    },
    /// Install the fault reply MAC key from the current Ready Entropy BootRoot's local
    /// SystemSecret mapping. `source` is a synchronous current-process address, never a
    /// transferable object or forwarding authority; the kernel validates ownership and reads
    /// exactly [`BOOT_FAULT_REPLY_KEY_BYTES`] bytes.
    BootInstallFaultReplyKey {
        source: u64,
    },
    /// The actual sealed current PM may inspect one original physical Process slot. No
    /// caller-provided Process/PM identity or generic ProcessSelf right authorizes this call.
    PmDiscoverReclaimTarget {
        cursor: u32,
        deadline: AbsoluteDeadline,
    },
}

impl CurrentExecutionRequest {
    pub const fn operation(self) -> CurrentExecutionOperation {
        match self {
            Self::Yield => CurrentExecutionOperation::Yield,
            Self::ThreadExit { .. } => CurrentExecutionOperation::ThreadExit,
            Self::ProcessExitDeclare { .. } => CurrentExecutionOperation::ProcessExitDeclare,
            Self::BootRootReady { .. } => CurrentExecutionOperation::BootRootReady,
            Self::BootRootReadyFailed { .. } => CurrentExecutionOperation::BootRootReadyFailed,
            Self::BootInstallFaultReplyKey { .. } => {
                CurrentExecutionOperation::BootInstallFaultReplyKey
            }
            Self::PmDiscoverReclaimTarget { .. } => {
                CurrentExecutionOperation::PmDiscoverReclaimTarget
            }
        }
    }
}

/// 寄存器解码后的三类逻辑请求。它不是额外 wire layout。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodedKernelRequest {
    CapInvoke(CapInvokeRequest),
    WaitControl(WaitControlRequest),
    CurrentExecution(CurrentExecutionRequest),
}

/// 对 `a7` 与 `a0..a6` 做无副作用的第一阶段解码。
///
/// 该函数只处理 ABI 可以独立判断的结构约束；handle table、rights、deadline 当前
/// 值、BufferHandle 长度和 provider schema 必须在 effect/reservation 前继续校验。
pub fn decode_request(
    call_raw: u64,
    request: TrapRequestWords,
) -> Result<DecodedKernelRequest, KernelStatus> {
    let call = KernelCall::from_raw(call_raw).ok_or(KernelStatus::UnknownKernelCall)?;
    match call {
        KernelCall::CapInvoke => decode_cap_invoke(request.words),
        KernelCall::WaitControl => decode_wait_control(request.words),
        KernelCall::CurrentExecution => decode_current_execution(request.words),
    }
}

fn decode_deadline(ticks: u64, epoch_word: u64) -> Result<AbsoluteDeadline, KernelStatus> {
    if epoch_word >> 32 != 0 {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(AbsoluteDeadline::new(ticks, epoch_word as u32))
}

fn decode_optional_buffer(raw: u64) -> Result<RawHandle, KernelStatus> {
    if raw == 0 {
        return Ok(RawHandle::INVALID);
    }
    let handle = RawHandle::from_raw_unchecked(raw);
    let parts = handle.decode().ok_or(KernelStatus::InvalidHandle)?;
    if parts.kind != HandleType::Buffer {
        return Err(KernelStatus::WrongHandleType);
    }
    Ok(handle)
}

fn decode_cap_invoke(words: [u64; 7]) -> Result<DecodedKernelRequest, KernelStatus> {
    let target = RawHandle::from_raw_unchecked(words[0]);
    let target_parts = target.decode().ok_or(KernelStatus::InvalidHandle)?;
    let control = CapInvokeControl::from_raw(words[1]).ok_or(KernelStatus::InvalidDescriptor)?;
    let deadline = decode_deadline(words[2], words[3])?;

    match control.inline_count() {
        0 if words[4] != 0 || words[5] != 0 => return Err(KernelStatus::InvalidDescriptor),
        1 if words[5] != 0 => return Err(KernelStatus::InvalidDescriptor),
        _ => {}
    }

    let descriptor = decode_optional_buffer(words[6])?;
    if control.attachment_count() != 0 && descriptor == RawHandle::INVALID {
        return Err(KernelStatus::InvalidDescriptor);
    }

    // Meta operation 有唯一 canonical wire shape。Close 是不带 deadline 的
    // local table mutation；Restrict/Duplicate 的 deadline/budget 是要写入 child
    // grant 的 ceiling，只能从 exact GrantRestriction 读取，不能和调用 deadline
    // 或普通 InvocationDescriptor 混用。
    let operation = control.operation().0;
    match operation {
        value if value == META_OPERATION_CLOSE.0 => {
            if control.mode() != InvokeMode::Blocking
                || control.inline_count() != 0
                || control.attachment_count() != 0
                || words[2] != 0
                || words[3] != 0
                || descriptor != RawHandle::INVALID
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
        }
        value
            if (value == META_OPERATION_RESTRICT.0 || value == META_OPERATION_DUPLICATE.0)
                && (control.mode() != InvokeMode::Blocking
                    || control.inline_count() != 0
                    || control.attachment_count() != 0
                    || words[2] != 0
                    || words[3] != 0
                    || descriptor == RawHandle::INVALID) =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        _ => {}
    }

    // Kernel-intrinsic operations have one exact transport shape. The shared decoder rejects
    // malformed requests before a lifecycle authority, descriptor buffer, or handle table can be
    // touched. Descriptor contents remain an object-authority concern, but the control count is
    // already an authenticated part of this register image and must not be ignored.
    let has_finite_deadline = deadline.clock_epoch != 0;
    match (target_parts.kind, control.operation()) {
        (HandleType::Endpoint, ENDPOINT_OPERATION_MINT_SERVICE_REFERENCE)
            if control.mode() != InvokeMode::Blocking || !matches!(control.inline_count(),0|2)
                || (control.inline_count()==2 && (words[5]==0
                    || RawHandle::from_raw_unchecked(words[4]).decode().is_none_or(|h|h.kind!=HandleType::ServiceReference)))
                || control.attachment_count() != 0 || !has_finite_deadline
                || descriptor == RawHandle::INVALID =>
        { return Err(KernelStatus::InvalidDescriptor); }
        (HandleType::ServiceReference, SERVICE_REFERENCE_OPERATION_HANDOFF_USER_ADMISSION)
        | (HandleType::Process, PROCESS_OPERATION_IMPORT_USER_ADMISSION)
            if control.mode() != InvokeMode::Blocking || control.inline_count() != 0
                || control.attachment_count() != 0 || !has_finite_deadline
                || descriptor != RawHandle::INVALID =>
        { return Err(KernelStatus::InvalidDescriptor); }
        (HandleType::ServiceReference, SERVICE_REFERENCE_OPERATION_REVOKE)
            if control.mode() != InvokeMode::Blocking || control.inline_count() != 0
                || control.attachment_count() != 0 || deadline != AbsoluteDeadline::new(0, 0)
                || descriptor != RawHandle::INVALID =>
        { return Err(KernelStatus::InvalidDescriptor); }
        (HandleType::ServiceReference, SERVICE_REFERENCE_OPERATION_RESOLVE)
            if control.mode() != InvokeMode::Blocking || control.inline_count() != 2
                || control.attachment_count() != 0 || !has_finite_deadline
                || words[5] == 0 || words[5].checked_add(SERVICE_REFERENCE_FACT_BYTES as u64).is_none()
                || descriptor == RawHandle::INVALID =>
        { return Err(KernelStatus::InvalidDescriptor); }
        (HandleType::Endpoint, ENDPOINT_OPERATION_FAULT_RECEIVE)
            if control.mode() != InvokeMode::Receive
                || control.inline_count() != 2
                || control.attachment_count() != 0
                || deadline != AbsoluteDeadline::new(0, 0)
                || words[4] == 0
                || words[5] != 192
                || words[4].checked_add(words[5]).is_none()
                || descriptor != RawHandle::INVALID =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::Endpoint, ENDPOINT_OPERATION_FAULT_REPLY)
            if control.mode() != InvokeMode::Blocking
                || control.inline_count() != 0
                || control.attachment_count() != 0
                || deadline != AbsoluteDeadline::new(0, 0)
                || descriptor == RawHandle::INVALID =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::Endpoint, ENDPOINT_OPERATION_RECEIVE)
            if control.mode() == InvokeMode::Receive
                && (control.inline_count() != 2
                    || control.attachment_count() != 0
                    || !has_finite_deadline
                    || words[4] == 0
                    || words[5] < RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u64
                    || words[5] > RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64
                    || words[4].checked_add(words[5]).is_none()
                    || descriptor != RawHandle::INVALID) =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::Endpoint, ENDPOINT_OPERATION_RECEIVE)
            if control.mode() != InvokeMode::Receive =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::Endpoint, _)
            if control.mode() == InvokeMode::Receive
                && !matches!(
                    control.operation(),
                    ENDPOINT_OPERATION_RECEIVE
                        | ENDPOINT_OPERATION_FAULT_RECEIVE
                        | ENDPOINT_OPERATION_FAULT_REPLY
                ) =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::Endpoint, operation)
            if operation != ENDPOINT_OPERATION_RECEIVE
                && operation.0 < META_OPERATION_CLOSE.0
                && (!has_finite_deadline
                    || !matches!(control.mode(), InvokeMode::Start | InvokeMode::Send)) =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::Invocation, INVOCATION_OPERATION_CANCEL)
            if control.mode() != InvokeMode::Blocking
                || control.inline_count() != 0
                || control.attachment_count() != 0
                || deadline != AbsoluteDeadline::new(0, 0)
                || descriptor != RawHandle::INVALID =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::Invocation, INVOCATION_OPERATION_TAKE_RESULT)
            if control.mode() != InvokeMode::Receive
                || control.inline_count() != 2
                || control.attachment_count() != 0
                || deadline != AbsoluteDeadline::new(0, 0)
                || words[4] == 0
                || words[5] < INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64
                || words[5] > INVOCATION_RESULT_ENVELOPE_MAX_BYTES as u64
                || words[4].checked_add(words[5]).is_none()
                || descriptor != RawHandle::INVALID =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::Invocation, operation)
            if control.mode() == InvokeMode::Receive
                && operation != INVOCATION_OPERATION_TAKE_RESULT =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::AuditStream, AUDIT_STREAM_OPERATION_DRAIN)
            if control.mode() != InvokeMode::Receive
                || control.inline_count() != 2
                || control.attachment_count() != 0
                || deadline != AbsoluteDeadline::new(0, 0)
                || words[4] == 0
                || words[5] != AUDIT_STREAM_RECORD_BYTES
                || words[4].checked_add(words[5]).is_none()
                || descriptor != RawHandle::INVALID =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::AuditStream, operation)
            if matches!(
                operation,
                AUDIT_STREAM_OPERATION_READ_PROGRESS
                    | AUDIT_STREAM_OPERATION_READ_BOOT_CHECKPOINT
                    | AUDIT_STREAM_OPERATION_SEAL_PREFIX
                    | AUDIT_STREAM_OPERATION_ACKNOWLEDGE_PREFIX
            ) && (control.mode() != InvokeMode::Blocking
                || control.inline_count()
                    != if matches!(operation, AUDIT_STREAM_OPERATION_READ_PROGRESS | AUDIT_STREAM_OPERATION_READ_BOOT_CHECKPOINT) {
                        1
                    } else {
                        2
                    }
                || control.attachment_count() != 0
                || deadline != AbsoluteDeadline::new(0, 0)
                || words[4] == 0
                || (matches!(operation, AUDIT_STREAM_OPERATION_READ_PROGRESS | AUDIT_STREAM_OPERATION_READ_BOOT_CHECKPOINT) && words[5] != 0)
                || (!matches!(operation, AUDIT_STREAM_OPERATION_READ_PROGRESS | AUDIT_STREAM_OPERATION_READ_BOOT_CHECKPOINT) && words[5] == 0)
                || descriptor != RawHandle::INVALID) =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::AuditStream, operation)
            if operation.0 < META_OPERATION_CLOSE.0
                && !matches!(
                    operation,
                    AUDIT_STREAM_OPERATION_DRAIN
                        | AUDIT_STREAM_OPERATION_READ_PROGRESS
                        | AUDIT_STREAM_OPERATION_READ_BOOT_CHECKPOINT
                        | AUDIT_STREAM_OPERATION_SEAL_PREFIX
                        | AUDIT_STREAM_OPERATION_ACKNOWLEDGE_PREFIX
                ) =>
        {
            return Err(KernelStatus::UnsupportedOperation);
        }
        (HandleType::Buffer, BUFFER_OPERATION_READ_CONTROL) => {
            let (offset,length)=buffer_control_read_range(words[5]).ok_or(KernelStatus::InvalidDescriptor)?;
            if control.mode()!=InvokeMode::Blocking || control.inline_count()!=2 || control.attachment_count()!=0
                || !has_finite_deadline || words[4]==0 || words[4].checked_add(length as u64).is_none()
                || offset.checked_add(length as u64).is_none() || descriptor!=RawHandle::INVALID {
                return Err(KernelStatus::InvalidDescriptor);
            }
        }
        (HandleType::Source, operation) if operation.0 < META_OPERATION_CLOSE.0 => {
            let request = CapInvokeRequest {
                target,
                control,
                deadline,
                inline_words: [words[4], words[5]],
                descriptor,
            };
            if operation == crate::sealed_object::SOURCE_OPERATION_READ_CONTENT {
                crate::sealed_object::validate_content_request(request)?;
            } else {
                crate::sealed_object::validate_observation_request(request)?;
            }
        }
        (HandleType::ByteSource, BYTE_SOURCE_OPERATION_READ)
        | (HandleType::ByteSink, BYTE_SINK_OPERATION_WRITE)
            if control.mode() != InvokeMode::Blocking
                || control.inline_count() != 2
                || control.attachment_count() != 0
                || deadline != AbsoluteDeadline::new(0, 0)
                || (words[4] == 0) != (words[5] == 0)
                || words[4].checked_add(words[5]).is_none()
                || descriptor != RawHandle::INVALID =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::ByteSource | HandleType::ByteSink, operation)
            if operation.0 < META_OPERATION_CLOSE.0 && operation != BYTE_SOURCE_OPERATION_READ =>
        {
            return Err(KernelStatus::UnsupportedOperation);
        }
        (HandleType::Reply, REPLY_OPERATION_COMMIT)
            if control.mode() != InvokeMode::Blocking
                || control.inline_count() != 2
                || words[2] > u32::MAX as u64
                || words[3] != 0
                || ((control.attachment_count() == 0) != (descriptor == RawHandle::INVALID)) =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::LaunchAuthority, LAUNCH_AUTHORITY_OPERATION_START_PREPARE)
            if control.mode() != InvokeMode::Blocking
                || control.inline_count() != 0
                || control.attachment_count() != 1
                || !has_finite_deadline
                || descriptor == RawHandle::INVALID =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::LaunchAuthority, LAUNCH_AUTHORITY_OPERATION_NARROW_SYSTEM)
            if control.mode() != InvokeMode::Blocking
                || control.inline_count() != 0
                || control.attachment_count() != 0
                || deadline != AbsoluteDeadline::new(0, 0)
                || descriptor == RawHandle::INVALID =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::StartPermit, START_PERMIT_OPERATION_STAGE_HANDLES)
            if control.mode() != InvokeMode::Blocking
                || control.inline_count() != 0
                || control.attachment_count() == 0
                || !has_finite_deadline
                || descriptor == RawHandle::INVALID =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::StartPermit, START_PERMIT_OPERATION_STAGE_PROCESS_SELF
            | START_PERMIT_OPERATION_CREATE_NAMESPACE)
            if control.mode() != InvokeMode::Blocking
                || control.inline_count() != 0
                || control.attachment_count() != 0
                || !has_finite_deadline
                || descriptor == RawHandle::INVALID =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::StartPermit, START_PERMIT_OPERATION_CREATE_ENDPOINT) => {
            crate::ordinary_endpoint::validate_request(CapInvokeRequest {
                target, control, deadline, inline_words: [words[4], words[5]], descriptor,
            })?;
        }
        (HandleType::StartPermit, START_PERMIT_OPERATION_COMMIT
            | START_PERMIT_OPERATION_ACQUIRE_TARGET_PROCESS)
            if control.mode() != InvokeMode::Blocking
                || control.inline_count() != 0
                || control.attachment_count() != 0
                || !has_finite_deadline
                || descriptor != RawHandle::INVALID =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::Namespace, operation) if operation.0 < META_OPERATION_CLOSE.0 => {
            crate::namespace::validate_request(CapInvokeRequest {
                target, control, deadline, inline_words: [words[4], words[5]], descriptor,
            })?;
        }
        (HandleType::Clock, CLOCK_OPERATION_NOW)
            if control.mode() != InvokeMode::Blocking
                || control.inline_count() != 0
                || control.attachment_count() != 0
                || deadline != AbsoluteDeadline::new(0, 0)
                || descriptor != RawHandle::INVALID =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::Process, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER)
            if control.mode() != InvokeMode::Blocking
                || control.inline_count() != 2
                || control.attachment_count() != 0
                || !has_finite_deadline
                || words[4] == 0
                || words[5] == 0
                || words[5] > PROCESS_CONTROL_BUFFER_MAX_BYTES
                || words[4].checked_add(words[5]).is_none()
                || descriptor != RawHandle::INVALID =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::BootMemoryHandoff, BOOT_MEMORY_HANDOFF_OPERATION_IMPORT_WINDOW_DESCRIBE)
            if control.mode() != InvokeMode::Blocking
                || control.inline_count() != 0
                || control.attachment_count() != 0
                || deadline != AbsoluteDeadline::new(0, 0)
                || descriptor != RawHandle::INVALID =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (HandleType::MemoryControl, operation)
            if is_memory_control_operation(operation)
                && (control.mode() != InvokeMode::Blocking
                    || control.inline_count() != 0
                    || control.attachment_count() != 0
                    || !has_finite_deadline
                    || descriptor == RawHandle::INVALID) =>
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        _ => {}
    }

    Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
        target,
        control,
        deadline,
        inline_words: [words[4], words[5]],
        descriptor,
    }))
}

fn decode_wait_control(words: [u64; 7]) -> Result<DecodedKernelRequest, KernelStatus> {
    let control = WaitControlWord::from_raw(words[0]).ok_or(KernelStatus::InvalidDescriptor)?;
    let deadline = decode_deadline(words[1], words[2])?;
    let arguments = match control.operation() {
        WaitOperation::WaitMany => {
            if words[3] != 0 || words[4] != 0 || words[5] != 0 {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let spec_buffer = decode_optional_buffer(words[6])?;
            if (control.spec_count() == 0) != (spec_buffer == RawHandle::INVALID) {
                return Err(KernelStatus::InvalidDescriptor);
            }
            WaitArguments::Many {
                spec_count: control.spec_count(),
                spec_buffer,
            }
        }
        WaitOperation::AtomicWait => {
            if control.spec_count() != 0 || words[6] != 0 {
                return Err(KernelStatus::InvalidDescriptor);
            }
            WaitArguments::AtomicWait {
                local_va: words[3],
                expected: words[4],
                width: AtomicWidth::from_raw(words[5]).ok_or(KernelStatus::InvalidDescriptor)?,
            }
        }
        WaitOperation::AtomicWakeOne | WaitOperation::AtomicWakeN => {
            if control.spec_count() != 0 || words[6] != 0 {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let maximum_count = match control.operation() {
                WaitOperation::AtomicWakeOne if words[4] == 0 => 1,
                WaitOperation::AtomicWakeN if words[4] != 0 => words[4],
                _ => return Err(KernelStatus::InvalidDescriptor),
            };
            WaitArguments::AtomicWake {
                local_va: words[3],
                maximum_count,
                width: AtomicWidth::from_raw(words[5]).ok_or(KernelStatus::InvalidDescriptor)?,
            }
        }
        WaitOperation::WaitOne => {
            if control.spec_count() != 0 || words[4] == 0 || words[4] >> 32 != 0 || words[6] != 0 {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let target = RawHandle::from_raw_unchecked(words[3]);
            target.decode().ok_or(KernelStatus::InvalidHandle)?;
            WaitArguments::One {
                target,
                interests: words[4] as u32,
                expected: words[5],
            }
        }
    };

    Ok(DecodedKernelRequest::WaitControl(WaitControlRequest {
        control,
        deadline,
        arguments,
    }))
}

fn decode_current_execution(words: [u64; 7]) -> Result<DecodedKernelRequest, KernelStatus> {
    let operation =
        CurrentExecutionOperation::from_raw(words[0]).ok_or(KernelStatus::UnsupportedOperation)?;
    let request = match operation {
        CurrentExecutionOperation::Yield => {
            if words[1..] != [0; 6] {
                return Err(KernelStatus::InvalidDescriptor);
            }
            CurrentExecutionRequest::Yield
        }
        CurrentExecutionOperation::ThreadExit => {
            if words[1] >> 32 != 0 || words[2..] != [0; 5] {
                return Err(KernelStatus::InvalidDescriptor);
            }
            CurrentExecutionRequest::ThreadExit {
                status: words[1] as u32,
            }
        }
        CurrentExecutionOperation::ProcessExitDeclare => {
            if words[1] >> 32 != 0 || words[2] >> 32 != 0 || words[3..] != [0; 4] {
                return Err(KernelStatus::InvalidDescriptor);
            }
            CurrentExecutionRequest::ProcessExitDeclare {
                status: words[1] as u32,
                requested_reason: words[2] as u32,
            }
        }
        CurrentExecutionOperation::BootRootReady => {
            if words[5] != 0 || words[6] != 0 {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let mut digest = [0u8; 32];
            digest[0..8].copy_from_slice(&words[1].to_le_bytes());
            digest[8..16].copy_from_slice(&words[2].to_le_bytes());
            digest[16..24].copy_from_slice(&words[3].to_le_bytes());
            digest[24..32].copy_from_slice(&words[4].to_le_bytes());
            if digest == [0; 32] {
                return Err(KernelStatus::InvalidDescriptor);
            }
            CurrentExecutionRequest::BootRootReady {
                ready_contract_digest: digest,
            }
        }
        CurrentExecutionOperation::BootRootReadyFailed => {
            if words[6] != 0 {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let stage_raw = (words[1] >> 32) as u32;
            let mm_stage = if stage_raw == 0 {
                None
            } else {
                let stage = MmInitializationFailureStage::from_raw(stage_raw)
                    .ok_or(KernelStatus::InvalidDescriptor)?;
                let status = KernelStatus::from_raw(words[1] as u32 as u64)
                    .ok_or(KernelStatus::InvalidDescriptor)?;
                if status == KernelStatus::Success {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                Some(stage)
            };
            let mut digest = [0u8; 32];
            digest[0..8].copy_from_slice(&words[2].to_le_bytes());
            digest[8..16].copy_from_slice(&words[3].to_le_bytes());
            digest[16..24].copy_from_slice(&words[4].to_le_bytes());
            digest[24..32].copy_from_slice(&words[5].to_le_bytes());
            if digest == [0; 32] {
                return Err(KernelStatus::InvalidDescriptor);
            }
            CurrentExecutionRequest::BootRootReadyFailed {
                status: words[1] as u32,
                mm_stage,
                failure_digest: digest,
            }
        }
        CurrentExecutionOperation::BootInstallFaultReplyKey => {
            if words[1] == 0
                || words[1]
                    .checked_add(BOOT_FAULT_REPLY_KEY_BYTES as u64)
                    .is_none()
                || words[2..] != [0; 5]
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            CurrentExecutionRequest::BootInstallFaultReplyKey { source: words[1] }
        }
        CurrentExecutionOperation::PmDiscoverReclaimTarget => {
            if words[1] > u32::MAX as u64
                || words[3] == 0
                || words[3] > u32::MAX as u64
                || words[4..] != [0; 3]
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let deadline = AbsoluteDeadline::new(words[2], words[3] as u32);
            if !deadline.is_well_formed() {
                return Err(KernelStatus::InvalidDescriptor);
            }
            CurrentExecutionRequest::PmDiscoverReclaimTarget {
                cursor: words[1] as u32,
                deadline,
            }
        }
    };
    Ok(DecodedKernelRequest::CurrentExecution(request))
}

const _: () = {
    assert!(size_of::<RawHandle>() == 8);
    assert!(align_of::<RawHandle>() == 8);
    assert!(size_of::<AbsoluteDeadline>() == 16);
    assert!(size_of::<HandleAttachment>() == 40);
    assert!(size_of::<GrantRestriction>() == 32);
    assert!(size_of::<InvocationDescriptorHeader>() == 32);
    assert!(size_of::<WaitSpec>() == 32);
    assert!(size_of::<TrapRequestWords>() == 56);
    assert!(size_of::<TrapResultWords>() == 32);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pm_discovery_has_one_current_execution_request_and_checked_scalar_domains() {
        let canonical = [6, 7, 1_500, 9, 0, 0, 0];
        assert_eq!(
            decode_request(
                KernelCall::CurrentExecution as u64,
                TrapRequestWords { words: canonical }
            ),
            Ok(DecodedKernelRequest::CurrentExecution(
                CurrentExecutionRequest::PmDiscoverReclaimTarget {
                    cursor: 7,
                    deadline: AbsoluteDeadline::new(1_500, 9),
                }
            ))
        );
        for (index, bad) in [
            (1, u32::MAX as u64 + 1),
            (3, 0),
            (3, u32::MAX as u64 + 1),
            (4, 1),
            (5, 1),
            (6, 1),
        ] {
            let mut words = canonical;
            words[index] = bad;
            assert_eq!(
                decode_request(
                    KernelCall::CurrentExecution as u64,
                    TrapRequestWords { words }
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        let mut maximum = canonical;
        maximum[1] = u32::MAX as u64;
        assert!(matches!(
            decode_request(
                KernelCall::CurrentExecution as u64,
                TrapRequestWords { words: maximum }
            ),
            Ok(DecodedKernelRequest::CurrentExecution(
                CurrentExecutionRequest::PmDiscoverReclaimTarget {
                    cursor: u32::MAX,
                    ..
                }
            ))
        ));
        assert_eq!(PROCESS_SELF_INTERFACE_REVISION, 6);
        assert_eq!(PROCESS_SELF_OPERATION_SET_ID, 0x534f_5350_5243_0006);
    }

    #[test]
    fn process_self_byte_channel_creation_is_opt_in() {
        assert_eq!(KERNEL_ABI_REVISION, 35);
        assert_eq!(PROCESS_OPERATION_CREATE_BYTE_CHANNEL, OperationId(8));
        assert_eq!(PROCESS_SELF_OPERATION_CREATE_BYTE_CHANNEL, OperationId(8));
        assert_eq!(PROCESS_RIGHT_CREATE_BYTE_CHANNEL, 1 << 3);
        assert_eq!(PROCESS_SELF_SUPPORTED_RIGHTS, 0x3b);
        assert_eq!(PROCESS_KNOWN_RIGHTS, 3);
        assert_eq!(PROCESS_KNOWN_RIGHTS & PROCESS_RIGHT_CREATE_BYTE_CHANNEL, 0);
    }

    #[test]
    fn pm_discovery_cursor_word_has_literal_outcomes_and_one_end_encoding() {
        use PmReclaimDiscoveryOutcome::{Empty, HandleTableFull, Target};
        for (next, outcome, word) in [
            (None, Empty, 0),
            (None, Target, 1),
            (None, HandleTableFull, 2),
            (Some(8), Empty, 36),
            (Some(8), Target, 37),
            (Some(8), HandleTableFull, 38),
            (Some(u32::MAX), Target, 0x4_0000_0001),
        ] {
            assert_eq!(pack_pm_reclaim_discovery_cursor(next, outcome), word);
            assert_eq!(
                unpack_pm_reclaim_discovery_cursor(word),
                Some((next, outcome))
            );
        }
        for bad in [3, 39, 0x4_0000_0004, 1u64 << 63, u64::MAX] {
            assert_eq!(unpack_pm_reclaim_discovery_cursor(bad), None);
        }
    }

    #[test]
    fn handle_round_trips_all_fields() {
        let handle = RawHandle::new(0x12_3456, 0x65_4321, HandleType::Endpoint).unwrap();
        assert_eq!(
            handle.decode(),
            Some(HandleParts {
                slot: 0x12_3456,
                generation: 0x65_4321,
                kind: HandleType::Endpoint,
            })
        );
        assert_eq!(handle.raw(), 0x0001_6543_2112_3456);
    }

    #[test]
    fn handle_rejects_invalid_generation_and_type() {
        assert_eq!(RawHandle::INVALID.decode(), None);
        assert_eq!(RawHandle::new(0, 0, HandleType::Process), None);
        assert_eq!(
            RawHandle::from_raw_unchecked(0xffff_0000_0100_0000).decode(),
            None
        );
        assert_eq!(RawHandle::new(0x0100_0000, 1, HandleType::Process), None);
    }

    #[test]
    fn v6_handle_type_partitions_are_exact_and_reserved_tags_fail_closed() {
        assert_eq!(HandleType::EnvView as u16, 18);
        assert_eq!(HandleType::Device as u16, 19);
        assert_eq!(HandleType::MemoryControl as u16, 20);
        assert_eq!(HandleType::BootMemoryHandoff as u16, 32);
        assert_eq!(HandleType::AuditStream as u16, 33);
        assert_eq!(HandleType::from_tag(18), Some(HandleType::EnvView));
        assert_eq!(HandleType::from_tag(19), Some(HandleType::Device));
        assert_eq!(HandleType::from_tag(20), Some(HandleType::MemoryControl));
        assert_eq!(
            HandleType::from_tag(32),
            Some(HandleType::BootMemoryHandoff)
        );
        assert_eq!(HandleType::from_tag(33), Some(HandleType::AuditStream));
        assert_eq!(HandleType::from_tag(21), Some(HandleType::Source));
        assert_eq!(HandleType::from_tag(22), Some(HandleType::ServiceReference));
        assert_eq!(HandleType::from_tag(31), None);
        assert_eq!(HandleType::from_tag(34), None);
        assert_eq!(HandleType::from_tag(63), None);
        assert_eq!(HandleType::from_tag(64), None);
    }

    #[test]
    fn audit_stream_drain_has_one_exact_receive_shape() {
        let target = RawHandle::new(7, 3, HandleType::AuditStream).unwrap();
        let control =
            CapInvokeControl::new(AUDIT_STREAM_OPERATION_DRAIN, InvokeMode::Receive, 2, 0).unwrap();
        let canonical = TrapRequestWords {
            words: [
                target.raw(),
                control.raw(),
                0,
                0,
                0x20_000,
                AUDIT_STREAM_RECORD_BYTES,
                0,
            ],
        };
        assert!(matches!(
            decode_request(KernelCall::CapInvoke as u64, canonical),
            Ok(DecodedKernelRequest::CapInvoke(_))
        ));
        for (word, value) in [
            (2, 1),
            (3, 1),
            (4, 0),
            (5, 655),
            (6, RawHandle::new(1, 1, HandleType::Buffer).unwrap().raw()),
        ] {
            let mut malformed = canonical;
            malformed.words[word] = value;
            assert_eq!(
                decode_request(KernelCall::CapInvoke as u64, malformed),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        let unknown = TrapRequestWords {
            words: [
                target.raw(),
                CapInvokeControl::new(OperationId(5), InvokeMode::Receive, 2, 0)
                    .unwrap()
                    .raw(),
                0,
                0,
                0x20_000,
                AUDIT_STREAM_RECORD_BYTES,
                0,
            ],
        };
        assert_eq!(
            decode_request(KernelCall::CapInvoke as u64, unknown),
            Err(KernelStatus::UnsupportedOperation)
        );
    }

    #[test]
    fn audit_stream_prefix_ops_require_generation_cut_and_blocking_shape() {
        let target = RawHandle::new(7, 3, HandleType::AuditStream).unwrap();
        for (operation, count, cut) in [
            (AUDIT_STREAM_OPERATION_READ_PROGRESS, 1, 0),
            (AUDIT_STREAM_OPERATION_SEAL_PREFIX, 2, 12),
            (AUDIT_STREAM_OPERATION_ACKNOWLEDGE_PREFIX, 2, 12),
        ] {
            let control = CapInvokeControl::new(operation, InvokeMode::Blocking, count, 0).unwrap();
            let canonical = TrapRequestWords {
                words: [target.raw(), control.raw(), 0, 0, 9, cut, 0],
            };
            assert!(matches!(
                decode_request(KernelCall::CapInvoke as u64, canonical),
                Ok(DecodedKernelRequest::CapInvoke(_))
            ));
            for (word, value) in [
                (4, 0),
                (6, RawHandle::new(1, 1, HandleType::Buffer).unwrap().raw()),
            ] {
                let mut malformed = canonical;
                malformed.words[word] = value;
                assert_eq!(
                    decode_request(KernelCall::CapInvoke as u64, malformed),
                    Err(KernelStatus::InvalidDescriptor)
                );
            }
            let mut bad_cut = canonical;
            bad_cut.words[5] = if count == 1 { 1 } else { 0 };
            assert_eq!(
                decode_request(KernelCall::CapInvoke as u64, bad_cut),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[test]
    fn process_reclaim_observation_has_canonical_wire_shapes() {
        use ProcessReclaimBlocker as B;
        use ProcessReclaimPhase as P;
        let term = ProcessReclaimObservation::new(P::ExitPending, 12, B::Pending, 5, 0).unwrap();
        assert_eq!(term.to_result_words(), [0x1c04, 5, 0]);
        assert_eq!(ProcessReclaimObservation::from_result_words(term.to_result_words()), Some(term));
        let complete = ProcessReclaimObservation::new(P::Completed, 0, B::None, 5, 7).unwrap();
        assert_eq!(complete.to_result_words(), [6, 5, 7]);
        for words in [
            [0x4000 | 2, 0, 0], // reserved high bits
            [0x3000 | 0x1104, 5, 0], // reserved blocker
            [0x0104, 5, 0], // Term without required AS pending
            [0x1104, 0, 0], // Term without nonzero exit
            [6, 5, 0], // Completed without nonzero sequence
            [0x0201, 0, 0], // no-Term phase with pending/blocker
            [0x0804, 5, 0], // backing without AS
        ] {
            assert!(ProcessReclaimObservation::from_result_words(words).is_none(), "{words:?}");
        }
        assert!(ProcessReclaimObservation::new(P::Live, 0, B::None, 0, 0).is_some());
        assert!(ProcessReclaimObservation::new(P::Reclaiming, 4, B::None, 5, 0).is_some());
    }

    #[test]
    fn process_reclaim_request_decoder_accepts_only_canonical_operations() {
        let target = RawHandle::new(4, 9, HandleType::Process).unwrap();
        let deadline = AbsoluteDeadline::new(123, 7);
        let make = |op, count, inline_words, descriptor, attachment_count, deadline| CapInvokeRequest {
            target,
            control: CapInvokeControl::new(op, InvokeMode::Blocking, count, attachment_count).unwrap(),
            deadline,
            inline_words,
            descriptor,
        };
        assert_eq!(
            ProcessReclaimRequest::decode(make(PROCESS_OPERATION_OBSERVE_RECLAIM, 0, [0, 0], RawHandle::INVALID, 0, deadline)),
            Ok(ProcessReclaimRequest::Observe)
        );
        assert_eq!(
            ProcessReclaimRequest::decode(make(PROCESS_OPERATION_PROGRESS_RECLAIM, 2, [9, u64::MAX], RawHandle::INVALID, 0, deadline)),
            Ok(ProcessReclaimRequest::Progress { exit: 9, expected_sequence: u64::MAX })
        );
        assert_eq!(
            ProcessReclaimRequest::decode(make(PROCESS_OPERATION_STOP, 1, [17, 0], RawHandle::INVALID, 0, deadline)),
            Ok(ProcessReclaimRequest::Stop { lifecycle_epoch: 17 })
        );
        for request in [
            make(PROCESS_OPERATION_OBSERVE_RECLAIM, 0, [0, 0], RawHandle::INVALID, 1, deadline),
            make(PROCESS_OPERATION_OBSERVE_RECLAIM, 1, [0, 0], RawHandle::INVALID, 0, deadline),
            make(PROCESS_OPERATION_PROGRESS_RECLAIM, 2, [0, 1], RawHandle::INVALID, 0, deadline),
            make(PROCESS_OPERATION_PROGRESS_RECLAIM, 2, [9, 1], RawHandle::new(1, 1, HandleType::Buffer).unwrap(), 0, deadline),
            make(PROCESS_OPERATION_PROGRESS_RECLAIM, 1, [9, 1], RawHandle::INVALID, 0, deadline),
            make(PROCESS_OPERATION_PROGRESS_RECLAIM, 2, [9, 1], RawHandle::INVALID, 0, AbsoluteDeadline::new(123, 0)),
            make(PROCESS_OPERATION_STOP, 1, [0, 0], RawHandle::INVALID, 0, deadline),
            make(PROCESS_OPERATION_STOP, 1, [17, 1], RawHandle::INVALID, 0, deadline),
            make(PROCESS_OPERATION_STOP, 0, [17, 0], RawHandle::INVALID, 0, deadline),
            make(PROCESS_OPERATION_STOP, 1, [17, 0], RawHandle::INVALID, 1, deadline),
            make(PROCESS_OPERATION_STOP, 1, [17, 0], RawHandle::new(1, 1, HandleType::Buffer).unwrap(), 0, deadline),
            make(PROCESS_OPERATION_STOP, 1, [17, 0], RawHandle::INVALID, 0, AbsoluteDeadline::new(123, 0)),
        ] {
            assert_eq!(ProcessReclaimRequest::decode(request), Err(KernelStatus::InvalidDescriptor));
        }
    }

    #[test]
    fn process_completion_requests_and_ack_outcomes_are_canonical() {
        let target = RawHandle::new(4, 9, HandleType::Process).unwrap();
        let deadline = AbsoluteDeadline::new(123, 7);
        let make = |op, count, inline_words, descriptor, deadline| CapInvokeRequest {
            target,
            control: CapInvokeControl::new(op, InvokeMode::Blocking, count, 0).unwrap(),
            deadline,
            inline_words,
            descriptor,
        };
        assert_eq!(
            ProcessReclaimRequest::decode(make(PROCESS_OPERATION_READ_COMPLETION, 2, [11, 0x4000], RawHandle::INVALID, deadline)),
            Ok(ProcessReclaimRequest::ReadCompletion { exit: 11, output_va: 0x4000 })
        );
        assert_eq!(
            ProcessReclaimRequest::decode(make(PROCESS_OPERATION_ACK_COMPLETION, 1, [11, 0], RawHandle::INVALID, deadline)),
            Ok(ProcessReclaimRequest::AckCompletion { exit: 11 })
        );
        for request in [
            make(PROCESS_OPERATION_READ_COMPLETION, 2, [0, 0x4000], RawHandle::INVALID, deadline),
            make(PROCESS_OPERATION_READ_COMPLETION, 2, [11, 0], RawHandle::INVALID, deadline),
            make(PROCESS_OPERATION_READ_COMPLETION, 1, [11, 0x4000], RawHandle::INVALID, deadline),
            make(PROCESS_OPERATION_ACK_COMPLETION, 1, [0, 0], RawHandle::INVALID, deadline),
            make(PROCESS_OPERATION_ACK_COMPLETION, 1, [11, 1], RawHandle::INVALID, deadline),
            make(PROCESS_OPERATION_ACK_COMPLETION, 2, [11, 0], RawHandle::INVALID, deadline),
        ] {
            assert_eq!(ProcessReclaimRequest::decode(request), Err(KernelStatus::InvalidDescriptor));
        }
        let max = RawHandle::GENERATION_MASK as u32;
        assert_eq!(ProcessCompletionAckOutcome::from_result_words([0, 0, 0], 7), Some(ProcessCompletionAckOutcome::Acknowledged));
        assert_eq!(ProcessCompletionAckOutcome::from_result_words([1, 8, 0], 7), Some(ProcessCompletionAckOutcome::HistoryReplaced { generation: 8 }));
        for (words, old_generation) in [
            ([0, 0, 1], 7), ([2, 8, 0], 7), ([1, 7, 0], 7), ([1, max as u64 + 1, 0], 7),
            ([1, 8, 1], 7), ([1, 1, 0], 0), ([1, 8, 0], max),
        ] {
            assert_eq!(ProcessCompletionAckOutcome::from_result_words(words, old_generation), None);
        }
    }

    #[test]
    fn process_boot_context_observation_requires_three_nonzero_sealed_ids() {
        let observation = ProcessBootContextObservation::new(7, 11, 13).unwrap();
        assert_eq!(observation.boot_generation(), 7);
        assert_eq!(observation.root_role(), 11);
        assert_eq!(observation.system_workspace(), 13);
        assert_eq!(
            ProcessBootContextObservation::from_result_words(observation.to_result_words()),
            Some(observation)
        );
        for words in [[0, 11, 13], [7, 0, 13], [7, 11, 0]] {
            assert_eq!(
                ProcessBootContextObservation::from_result_words(words),
                None
            );
        }
    }

    #[test]
    fn buffer_local_window_observation_is_page_aligned_and_access_exact() {
        let read_only =
            BufferLocalWindowObservation::new(0x4000_0000, 2 * 4096, BUFFER_RIGHT_READ).unwrap();
        assert_eq!(
            BufferLocalWindowObservation::from_result_words(read_only.to_result_words()),
            Some(read_only)
        );
        let read_write = BufferLocalWindowObservation::new(
            0x5000_0000,
            4096,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
        )
        .unwrap();
        assert_eq!(read_write.access(), 3);
        for words in [
            [0, 4096, BUFFER_RIGHT_READ],
            [0x4000_0001, 4096, BUFFER_RIGHT_READ],
            [0x4000_0000, 0, BUFFER_RIGHT_READ],
            [0x4000_0000, 4095, BUFFER_RIGHT_READ],
            [u64::MAX - 4095, 8192, BUFFER_RIGHT_READ],
            [0x4000_0000, 4096, 0],
            [0x4000_0000, 4096, BUFFER_RIGHT_WRITE],
            [0x4000_0000, 4096, BUFFER_RIGHT_READ | BUFFER_RIGHT_BIND_DMA],
        ] {
            assert_eq!(BufferLocalWindowObservation::from_result_words(words), None);
        }
    }

    #[test]
    fn memory_control_descriptors_and_observations_are_canonical() {
        let address_space = MemoryControlAddressSpaceIdentity::new(7, 11).unwrap();
        let reservation = VirtualLayoutReservationId::new(5, 9).unwrap();
        let project = MemoryControlDeviceLayoutRequest::Project {
            address_space,
            reservation,
            gva: 0x4000_0000,
            length: 3 * MEMORY_CONTROL_PAGE_BYTES,
            writable: true,
        };
        let words = project.to_words();
        assert_eq!(project.word_count(), 5);
        assert_eq!(project.operation_units(), 3);
        assert_eq!(
            MemoryControlDeviceLayoutRequest::decode(
                project.operation(),
                &words[..project.word_count()],
            ),
            Ok(project)
        );
        assert_eq!(
            MemoryControlDeviceLayoutRequest::decode(project.operation(), &words[..4]),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut malformed = words;
        malformed[4] = 2;
        assert_eq!(
            MemoryControlDeviceLayoutRequest::decode(project.operation(), &malformed),
            Err(KernelStatus::InvalidDescriptor)
        );

        for request in [
            MemoryControlDeviceLayoutRequest::Cancel {
                address_space,
                reservation,
            },
            MemoryControlDeviceLayoutRequest::Observe {
                address_space,
                reservation,
            },
            MemoryControlDeviceLayoutRequest::AcknowledgeRelease {
                address_space,
                reservation,
            },
        ] {
            let words = request.to_words();
            assert_eq!(request.word_count(), 2);
            assert_eq!(request.operation_units(), 1);
            assert_eq!(
                MemoryControlDeviceLayoutRequest::decode(request.operation(), &words[..2]),
                Ok(request)
            );
            assert_eq!(
                MemoryControlDeviceLayoutRequest::decode(request.operation(), &words),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        assert_eq!(
            MemoryControlDeviceLayoutRequest::decode(OperationId(9), &words[..2]),
            Err(KernelStatus::UnsupportedOperation)
        );

        let reserved = MemoryControlDeviceLayoutObservation::new(
            MemoryControlDeviceLayoutPhase::DeviceReserved,
            None,
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            MemoryControlDeviceLayoutObservation::from_result_words(reserved.to_result_words()),
            Some(reserved)
        );
        let live = MemoryControlDeviceLayoutObservation::new(
            MemoryControlDeviceLayoutPhase::DeviceLive,
            Some(3),
            Some(7),
            Some(13),
        )
        .unwrap();
        assert_eq!(
            MemoryControlDeviceLayoutObservation::from_result_words(live.to_result_words()),
            Some(live)
        );
        assert!(MemoryControlDeviceLayoutObservation::new(
            MemoryControlDeviceLayoutPhase::DeviceLive,
            None,
            None,
            None,
        )
        .is_none());
        assert!(MemoryControlDeviceLayoutObservation::from_result_words([1, 1, 0]).is_none());
    }

    #[test]
    fn memory_control_v3_window_descriptors_contain_only_exact_selectors() {
        assert_eq!(
            MEMORY_CONTROL_INTERFACE_REVISION,
            if cfg!(feature = "c4-memory-import") {
                8
            } else {
                3
            }
        );
        assert_eq!(
            MEMORY_CONTROL_KNOWN_RIGHTS,
            if cfg!(feature = "c4-memory-import") {
                0x1ff
            } else {
                0x3f
            }
        );
        assert!(is_memory_control_operation(
            MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW
        ));
        let request = MemoryControlPublishPinnedDmaWindowRequest::new(
            MemoryControlAddressSpaceIdentity::new(7, 11).unwrap(),
            MemoryControlProcessIdentity::new(13, 17).unwrap(),
            19,
            DmaWindowProfileKey::new(23).unwrap(),
        )
        .unwrap();
        let words = request.to_words();
        assert_eq!(
            MemoryControlPublishPinnedDmaWindowRequest::decode(&words),
            Ok(request)
        );
        assert_eq!(
            MemoryControlPublishPinnedDmaWindowRequest::decode(&words[..3]),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut malformed = words;
        malformed[2] = 0;
        assert_eq!(
            MemoryControlPublishPinnedDmaWindowRequest::decode(&malformed),
            Err(KernelStatus::InvalidDescriptor)
        );
        malformed = words;
        malformed[3] = 0;
        assert_eq!(
            MemoryControlPublishPinnedDmaWindowRequest::decode(&malformed),
            Err(KernelStatus::InvalidDescriptor)
        );

        let bulk = MemoryControlPublishBulkBufferWindowRequest::new(
            MemoryControlAddressSpaceIdentity::new(29, 31).unwrap(),
            MemoryControlProcessIdentity::new(37, 41).unwrap(),
            43,
            BulkBufferProfileKey::new(47).unwrap(),
            VirtualLayoutReservationId::new(53, 59).unwrap(),
            0x8000_0000,
        )
        .unwrap();
        let bulk_words = bulk.to_words();
        assert_eq!(
            MemoryControlPublishBulkBufferWindowRequest::decode(&bulk_words),
            Ok(bulk)
        );
        assert!(is_memory_control_operation(
            MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW
        ));
        #[cfg(feature = "c4-memory-import")]
        let peer = MemoryControlPublishBulkBufferWindowRequest::new_peer_source(
            bulk.owner_address_space(),
            bulk.owner_process(),
            bulk.request_id(),
            bulk.profile_key(),
        )
        .unwrap();
        #[cfg(feature = "c4-memory-import")]
        {
            assert!(peer.is_peer_source());
            assert_eq!(MemoryControlPublishBulkBufferWindowRequest::decode(&peer.to_words()), Ok(peer));
        }
        assert_eq!(
            MemoryControlPublishBulkBufferWindowRequest::decode(&bulk_words[..5]),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut malformed_bulk = bulk_words;
        malformed_bulk[4] = 0;
        assert_eq!(
            MemoryControlPublishBulkBufferWindowRequest::decode(&malformed_bulk),
            Err(KernelStatus::InvalidDescriptor)
        );
        malformed_bulk = bulk_words;
        malformed_bulk[5] += 1;
        assert_eq!(
            MemoryControlPublishBulkBufferWindowRequest::decode(&malformed_bulk),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn device_mmio_map_descriptor_is_exact_little_endian_and_fail_closed() {
        let descriptor = DeviceMmioMapDescriptor::new(
            3,
            7,
            VirtualLayoutReservationId::new(5, 9).unwrap(),
            0x2000,
            0x4000_0000,
            crate::device_gateway::DEVICE_PAGE_BYTES,
            true,
        )
        .unwrap();
        let bytes = descriptor.to_le_bytes();
        assert_eq!(bytes.len(), DEVICE_MMIO_MAP_DESCRIPTOR_BYTES);
        assert_eq!(DeviceMmioMapDescriptor::from_le_bytes(bytes), descriptor);
        assert!(descriptor.is_well_formed());
        assert_eq!(descriptor.window_index(), 3);
        assert_eq!(descriptor.mapping_key(), 7);
        assert_eq!(
            descriptor.layout_reservation(),
            VirtualLayoutReservationId::new(5, 9)
        );
        assert!(descriptor.writable());

        let mut malformed = bytes;
        malformed[12] = 1;
        assert!(!DeviceMmioMapDescriptor::from_le_bytes(malformed).is_well_formed());
        malformed = bytes;
        malformed[8] |= 2;
        assert!(!DeviceMmioMapDescriptor::from_le_bytes(malformed).is_well_formed());
        malformed = bytes;
        malformed[16..24].copy_from_slice(&0u64.to_le_bytes());
        assert!(!DeviceMmioMapDescriptor::from_le_bytes(malformed).is_well_formed());
        malformed = bytes;
        malformed[24..32].copy_from_slice(&0u64.to_le_bytes());
        assert!(!DeviceMmioMapDescriptor::from_le_bytes(malformed).is_well_formed());
    }

    #[test]
    fn device_dma_bind_descriptor_accepts_only_typed_aligned_buffer_windows() {
        let buffer = RawHandle::new(11, 7, HandleType::Buffer).unwrap();
        let descriptor = DeviceDmaBindDescriptor::new(
            19,
            buffer,
            0x2000,
            0x4000,
            crate::device_gateway::DmaDirection::DeviceWrites,
        )
        .unwrap();
        let bytes = descriptor.to_le_bytes();
        assert_eq!(bytes.len(), DEVICE_DMA_BIND_DESCRIPTOR_BYTES);
        assert_eq!(DeviceDmaBindDescriptor::from_le_bytes(bytes), descriptor);
        assert_eq!(descriptor.binding_key(), 19);
        assert_eq!(descriptor.buffer_handle(), buffer);
        assert_eq!(descriptor.buffer_offset(), 0x2000);
        assert_eq!(descriptor.length(), 0x4000);
        assert_eq!(
            descriptor.direction(),
            Some(crate::device_gateway::DmaDirection::DeviceWrites)
        );

        assert!(DeviceDmaBindDescriptor::new(
            0,
            buffer,
            0,
            0x1000,
            crate::device_gateway::DmaDirection::DeviceReads,
        )
        .is_none());
        assert!(DeviceDmaBindDescriptor::new(
            1,
            RawHandle::new(11, 7, HandleType::File).unwrap(),
            0,
            0x1000,
            crate::device_gateway::DmaDirection::DeviceReads,
        )
        .is_none());
        assert!(DeviceDmaBindDescriptor::new(
            1,
            buffer,
            1,
            0x1000,
            crate::device_gateway::DmaDirection::DeviceReads,
        )
        .is_none());

        let mut malformed = bytes;
        malformed[7] = 1;
        assert!(!DeviceDmaBindDescriptor::from_le_bytes(malformed).is_well_formed());
        malformed = bytes;
        malformed[6] = 0;
        assert!(!DeviceDmaBindDescriptor::from_le_bytes(malformed).is_well_formed());
        malformed = bytes;
        malformed[16..24].copy_from_slice(&RawHandle::INVALID.raw().to_le_bytes());
        assert!(!DeviceDmaBindDescriptor::from_le_bytes(malformed).is_well_formed());
    }

    #[test]
    fn device_block_namespace_observation_is_a_canonical_policy_projection() {
        let observation = DeviceBlockNamespaceObservation::new(67_584, 512).unwrap();
        assert_eq!(observation.physical_start_lba(), 67_584);
        assert_eq!(observation.logical_block_bytes(), 512);
        assert_eq!(observation.normal_capacity_blocks(100_000), Some(32_416));
        assert_eq!(observation.normal_capacity_blocks(67_584), None);
        assert_eq!(observation.physical_lba(0), Some(67_584));
        assert_eq!(observation.physical_lba(42), Some(67_626));
        assert_eq!(observation.to_result_words(), [67_584, 512, 0]);
        assert_eq!(
            DeviceBlockNamespaceObservation::from_result_words([67_584, 512, 0]),
            Some(observation)
        );
        assert!(DeviceBlockNamespaceObservation::new(0, 512).is_none());
        assert!(DeviceBlockNamespaceObservation::new(67_584, 768).is_none());
        assert!(DeviceBlockNamespaceObservation::new(67_584, 8192).is_none());
        assert!(DeviceBlockNamespaceObservation::from_result_words([67_584, 512, 1]).is_none());
        assert!(DeviceBlockNamespaceObservation::from_result_words([
            67_584,
            u64::from(u32::MAX) + 1,
            0,
        ])
        .is_none());
        let overflowing = DeviceBlockNamespaceObservation::new(u64::MAX, 512).unwrap();
        assert_eq!(overflowing.physical_lba(1), None);
    }

    #[test]
    fn audit_and_reentrancy_statuses_remain_exact_v6_transport_errors() {
        assert_eq!(KernelStatus::AuditUnavailable as u64, 20);
        assert_eq!(
            KernelStatus::from_raw(20),
            Some(KernelStatus::AuditUnavailable)
        );
        assert_eq!(KernelStatus::ReentrantCall as u64, 21);
        assert_eq!(
            KernelStatus::from_raw(21),
            Some(KernelStatus::ReentrantCall)
        );
        assert_eq!(KernelStatus::WrongState as u64, 22);
        assert_eq!(KernelStatus::from_raw(22), Some(KernelStatus::WrongState));
        assert_eq!(KernelStatus::from_raw(23), None);
    }

    #[test]
    fn cap_control_rejects_unknown_or_oversized_values() {
        let control =
            CapInvokeControl::new(OperationId(0xfeed_beef), InvokeMode::Start, 2, 8).unwrap();
        assert_eq!(CapInvokeControl::from_raw(control.raw()), Some(control));
        assert_eq!(control.operation(), OperationId(0xfeed_beef));
        assert_eq!(control.mode(), InvokeMode::Start);
        assert_eq!(control.inline_count(), 2);
        assert_eq!(control.attachment_count(), 8);
        assert_eq!(
            CapInvokeControl::new(OperationId(0), InvokeMode::Send, 3, 0),
            None
        );
        assert_eq!(CapInvokeControl::from_raw(1u64 << 63), None);
    }

    #[test]
    fn wait_control_requires_zero_reserved_bits() {
        let control = WaitControlWord::new(WaitOperation::WaitMany, MAX_WAIT_SPECS).unwrap();
        assert_eq!(WaitControlWord::from_raw(control.raw()), Some(control));
        assert_eq!(control.operation(), WaitOperation::WaitMany);
        assert_eq!(control.spec_count(), MAX_WAIT_SPECS);
        assert_eq!(WaitControlWord::from_raw(control.raw() | (1 << 16)), None);
    }

    #[test]
    fn wire_layouts_are_stable() {
        assert_eq!(size_of::<RawHandle>(), 8);
        assert_eq!(size_of::<AbsoluteDeadline>(), 16);
        assert_eq!(core::mem::offset_of!(AbsoluteDeadline, ticks), 0);
        assert_eq!(core::mem::offset_of!(AbsoluteDeadline, clock_epoch), 8);
        assert_eq!(core::mem::offset_of!(AbsoluteDeadline, reserved), 12);
        assert_eq!(size_of::<HandleAttachment>(), 40);
        assert_eq!(core::mem::offset_of!(HandleAttachment, handle), 0);
        assert_eq!(core::mem::offset_of!(HandleAttachment, rights), 8);
        assert_eq!(core::mem::offset_of!(HandleAttachment, deadline_ticks), 16);
        assert_eq!(
            core::mem::offset_of!(HandleAttachment, operation_budget_ceiling),
            24
        );
        assert_eq!(core::mem::offset_of!(HandleAttachment, deadline_epoch), 32);
        assert_eq!(core::mem::offset_of!(HandleAttachment, transfer_mode), 36);
        assert_eq!(
            core::mem::offset_of!(HandleAttachment, delegation_depth),
            37
        );
        assert_eq!(core::mem::offset_of!(HandleAttachment, reserved), 38);
        assert_eq!(size_of::<GrantRestriction>(), 32);
        assert_eq!(core::mem::offset_of!(GrantRestriction, rights), 0);
        assert_eq!(core::mem::offset_of!(GrantRestriction, deadline_ticks), 8);
        assert_eq!(
            core::mem::offset_of!(GrantRestriction, operation_budget_ceiling),
            16
        );
        assert_eq!(core::mem::offset_of!(GrantRestriction, deadline_epoch), 24);
        assert_eq!(
            core::mem::offset_of!(GrantRestriction, delegation_depth),
            28
        );
        assert_eq!(core::mem::offset_of!(GrantRestriction, reserved), 29);
        assert_eq!(size_of::<InvocationDescriptorHeader>(), 32);
        assert_eq!(MAX_DESCRIPTOR_WORDS, 24);
        assert_eq!(MAX_INVOCATION_DESCRIPTOR_BYTES, 480);
        assert_eq!(
            core::mem::offset_of!(InvocationDescriptorHeader, abi_revision),
            0
        );
        assert_eq!(
            core::mem::offset_of!(InvocationDescriptorHeader, header_bytes),
            4
        );
        assert_eq!(core::mem::offset_of!(InvocationDescriptorHeader, flags), 6);
        assert_eq!(
            core::mem::offset_of!(InvocationDescriptorHeader, word_count),
            8
        );
        assert_eq!(
            core::mem::offset_of!(InvocationDescriptorHeader, attachment_count),
            10
        );
        assert_eq!(
            core::mem::offset_of!(InvocationDescriptorHeader, words_offset),
            12
        );
        assert_eq!(
            core::mem::offset_of!(InvocationDescriptorHeader, attachments_offset),
            16
        );
        assert_eq!(
            core::mem::offset_of!(InvocationDescriptorHeader, total_bytes),
            20
        );
        assert_eq!(
            core::mem::offset_of!(InvocationDescriptorHeader, context_handle_low),
            24
        );
        assert_eq!(
            core::mem::offset_of!(InvocationDescriptorHeader, context_handle_high),
            28
        );
        assert_eq!(size_of::<WaitSpec>(), 32);
        assert_eq!(core::mem::offset_of!(WaitSpec, target), 0);
        assert_eq!(core::mem::offset_of!(WaitSpec, interests), 8);
        assert_eq!(core::mem::offset_of!(WaitSpec, flags), 12);
        assert_eq!(core::mem::offset_of!(WaitSpec, expected), 16);
        assert_eq!(core::mem::offset_of!(WaitSpec, user_key), 24);
        assert_eq!(size_of::<TrapRequestWords>(), 56);
        assert_eq!(size_of::<TrapResultWords>(), 32);
    }

    #[test]
    fn grant_restriction_has_canonical_little_endian_encoding() {
        let record = GrantRestriction {
            rights: 0x0102_0304_0506_0708,
            deadline_ticks: 0x1112_1314_1516_1718,
            operation_budget_ceiling: 0x2122_2324_2526_2728,
            deadline_epoch: 0x3132_3334,
            delegation_depth: 0x41,
            reserved: [0, 0, 0],
        };
        let bytes = record.to_le_bytes();
        assert_eq!(&bytes[0..8], &[8, 7, 6, 5, 4, 3, 2, 1]);
        assert_eq!(&bytes[24..29], &[0x34, 0x33, 0x32, 0x31, 0x41]);
        assert_eq!(GrantRestriction::from_le_bytes(bytes), record);
    }

    #[test]
    fn invocation_descriptor_records_have_canonical_little_endian_encoding() {
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: 0,
            word_count: 1,
            attachment_count: 1,
            words_offset: 32,
            attachments_offset: 40,
            total_bytes: 80,
            context_handle_low: 0,
            context_handle_high: 0,
        };
        assert_eq!(
            InvocationDescriptorHeader::from_le_bytes(header.to_le_bytes()),
            header
        );
        assert!(header.has_valid_fixed_fields());
        assert_eq!(header.delegation_parent(), None);
        let parent = RawHandle::new(7, 9, HandleType::Reply).unwrap();
        let delegated = InvocationDescriptorHeader {
            flags: INVOCATION_DESCRIPTOR_DELEGATED,
            context_handle_low: parent.raw() as u32,
            context_handle_high: (parent.raw() >> 32) as u32,
            ..header
        };
        assert!(delegated.has_valid_fixed_fields());
        assert_eq!(delegated.delegation_parent(), Some(parent));
        assert!(!InvocationDescriptorHeader { flags: 4, ..header }.has_valid_fixed_fields());

        let guard = RawHandle::new(8, 10, HandleType::Reply).unwrap();
        let own_guard = InvocationDescriptorHeader {
            flags: INVOCATION_DESCRIPTOR_OWN_GUARD,
            context_handle_low: guard.raw() as u32,
            context_handle_high: (guard.raw() >> 32) as u32,
            ..header
        };
        assert!(own_guard.has_valid_fixed_fields());
        assert_eq!(own_guard.own_guard(), Some(guard));
        assert_eq!(own_guard.delegation_parent(), None);

        let combined_guard_flags = InvocationDescriptorHeader {
            flags: INVOCATION_DESCRIPTOR_DELEGATED | INVOCATION_DESCRIPTOR_OWN_GUARD,
            ..own_guard
        };
        assert!(!combined_guard_flags.has_valid_fixed_fields());
        assert_eq!(combined_guard_flags.own_guard(), None);
        assert_eq!(combined_guard_flags.delegation_parent(), None);
        assert!(!InvocationDescriptorHeader {
            context_handle_low: 1,
            ..header
        }
        .has_valid_fixed_fields());
        let wrong_kind = RawHandle::new(7, 9, HandleType::Endpoint).unwrap();
        assert!(!InvocationDescriptorHeader {
            flags: INVOCATION_DESCRIPTOR_DELEGATED,
            context_handle_low: wrong_kind.raw() as u32,
            context_handle_high: (wrong_kind.raw() >> 32) as u32,
            ..header
        }
        .has_valid_fixed_fields());
        assert!(!InvocationDescriptorHeader {
            flags: INVOCATION_DESCRIPTOR_OWN_GUARD,
            context_handle_low: wrong_kind.raw() as u32,
            context_handle_high: (wrong_kind.raw() >> 32) as u32,
            ..header
        }
        .has_valid_fixed_fields());
        assert!(!InvocationDescriptorHeader {
            abi_revision: 13,
            ..own_guard
        }
        .has_valid_fixed_fields());
        let attachment = HandleAttachment {
            handle: RawHandle::new(3, 5, HandleType::Buffer).unwrap(),
            rights: 0x0102_0304_0506_0708,
            deadline_ticks: 0x1112_1314_1516_1718,
            operation_budget_ceiling: 0x2122_2324_2526_2728,
            deadline_epoch: 0x3132_3334,
            transfer_mode: TransferMode::Delegate as u8,
            delegation_depth: 2,
            reserved: 0,
        };
        assert_eq!(
            HandleAttachment::from_le_bytes(attachment.to_le_bytes()),
            attachment
        );
    }

    #[test]
    fn exact_delegate_descriptor_has_one_zero_restriction_attachment() {
        let source = RawHandle::new(3, 5, HandleType::Buffer).unwrap();
        let bytes = encode_exact_delegate_descriptor(source).unwrap();
        let mut header_bytes = [0; InvocationDescriptorHeader::BYTE_LEN];
        header_bytes.copy_from_slice(&bytes[..InvocationDescriptorHeader::BYTE_LEN]);
        let header = InvocationDescriptorHeader::from_le_bytes(header_bytes);
        assert!(header.has_valid_fixed_fields());
        assert_eq!(header.word_count, 0);
        assert_eq!(header.attachment_count, 1);
        assert_eq!(header.words_offset, 0);
        assert_eq!(
            header.attachments_offset,
            InvocationDescriptorHeader::BYTE_LEN as u32
        );
        assert_eq!(header.total_bytes as usize, EXACT_DELEGATE_DESCRIPTOR_BYTES);

        let mut attachment_bytes = [0; HandleAttachment::BYTE_LEN];
        attachment_bytes.copy_from_slice(&bytes[InvocationDescriptorHeader::BYTE_LEN..]);
        let attachment = HandleAttachment::from_le_bytes(attachment_bytes);
        assert!(attachment.is_well_formed());
        assert_eq!(attachment.handle, source);
        assert_eq!(attachment.transfer_mode, TransferMode::DelegateExact as u8);
        assert_eq!(attachment.rights, 0);
        assert_eq!(attachment.deadline_ticks, 0);
        assert_eq!(attachment.operation_budget_ceiling, 0);
        assert_eq!(attachment.deadline_epoch, 0);
        assert_eq!(attachment.delegation_depth, 0);

        let mut noncanonical = attachment;
        noncanonical.rights = 1;
        assert!(!noncanonical.is_well_formed());
        assert_eq!(encode_exact_delegate_descriptor(RawHandle::INVALID), None);
    }

    #[test]
    fn wait_spec_has_canonical_little_endian_encoding() {
        let record = WaitSpec {
            target: RawHandle::new(0x12_3456, 0x65_4321, HandleType::Invocation).unwrap(),
            interests: 0x0102_0304,
            flags: 0,
            expected: 0x1112_1314_1516_1718,
            user_key: 0x2122_2324_2526_2728,
        };
        let bytes = record.to_le_bytes();
        assert_eq!(&bytes[0..8], &record.target.raw().to_le_bytes());
        assert_eq!(&bytes[8..12], &record.interests.to_le_bytes());
        assert_eq!(&bytes[12..16], &[0; 4]);
        assert_eq!(&bytes[16..24], &record.expected.to_le_bytes());
        assert_eq!(&bytes[24..32], &record.user_key.to_le_bytes());
        assert_eq!(WaitSpec::from_le_bytes(bytes), record);
    }

    #[test]
    fn request_decoder_accepts_canonical_cap_invoke() {
        let target = RawHandle::new(7, 9, HandleType::Endpoint).unwrap();
        let control = CapInvokeControl::new(OperationId(42), InvokeMode::Start, 1, 0).unwrap();
        let request = TrapRequestWords {
            words: [target.raw(), control.raw(), 100, 3, 0x55, 0, 0],
        };
        assert_eq!(
            decode_request(KernelCall::CapInvoke as u64, request),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target,
                control,
                deadline: AbsoluteDeadline::new(100, 3),
                inline_words: [0x55, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
    }

    #[test]
    fn system_narrow_descriptor_and_wire_are_exact() {
        let valid = [7, 9, 100, 3, 2, 0];
        assert_eq!(
            SystemLaunchNarrowDescriptor::from_words(&valid)
                .unwrap()
                .words(),
            valid
        );
        let mut inherited = valid;
        inherited[2] = 0;
        inherited[3] = 0;
        assert_eq!(
            SystemLaunchNarrowDescriptor::from_words(&inherited)
                .unwrap()
                .words(),
            inherited
        );
        for words in [[7, 9, 0, 3, 2, 0], [7, 9, 100, 0, 2, 0]] {
            assert_eq!(
                SystemLaunchNarrowDescriptor::from_words(&words),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        let bytes = SystemLaunchNarrowDescriptor::from_words(&valid)
            .unwrap()
            .encode_buffer_descriptor()
            .unwrap();
        let header = InvocationDescriptorHeader::from_le_bytes(bytes[..32].try_into().unwrap());
        assert!(header.has_valid_fixed_fields());
        assert_eq!(
            (
                header.flags,
                header.word_count,
                header.attachment_count,
                header.words_offset,
                header.attachments_offset,
                header.total_bytes
            ),
            (0, 6, 0, 32, 0, 80)
        );
        assert_eq!(header.delegation_parent(), None);
        assert_eq!(header.own_guard(), None);
        for (chunk, word) in bytes[32..].chunks_exact(8).zip(valid) {
            assert_eq!(u64::from_le_bytes(chunk.try_into().unwrap()), word);
        }
        for index in [0, 1, 2, 3, 4] {
            let mut words = valid;
            words[index] = 0;
            assert_eq!(
                SystemLaunchNarrowDescriptor::from_words(&words),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        for index in [3, 4, 5] {
            let mut words = valid;
            words[index] = u32::MAX as u64 + 1;
            assert_eq!(
                SystemLaunchNarrowDescriptor::from_words(&words),
                Err(KernelStatus::InvalidDescriptor)
            );
            words[index] = u32::MAX as u64;
            assert!(SystemLaunchNarrowDescriptor::from_words(&words).is_ok());
        }
        assert!(SystemLaunchNarrowDescriptor::from_words(&valid[..5]).is_err());
        assert!(SystemLaunchNarrowDescriptor::from_words(&[7, 9, 100, 3, 2, 0, 0]).is_err());
        let issuer = RawHandle::new(5, 1, HandleType::LaunchAuthority).unwrap();
        let descriptor = RawHandle::new(6, 1, HandleType::Buffer).unwrap();
        let control = CapInvokeControl::new(
            LAUNCH_AUTHORITY_OPERATION_NARROW_SYSTEM,
            InvokeMode::Blocking,
            0,
            0,
        )
        .unwrap();
        let canonical = [issuer.raw(), control.raw(), 0, 0, 0, 0, descriptor.raw()];
        assert!(decode_request(
            KernelCall::CapInvoke as u64,
            TrapRequestWords { words: canonical }
        )
        .is_ok());
        for index in 2..6 {
            let mut words = canonical;
            words[index] = 1;
            assert_eq!(
                decode_request(KernelCall::CapInvoke as u64, TrapRequestWords { words }),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        let mut missing = canonical;
        missing[6] = 0;
        assert!(decode_request(
            KernelCall::CapInvoke as u64,
            TrapRequestWords { words: missing }
        )
        .is_err());
        for (mode, inline, attachments) in [
            (InvokeMode::Start, 0, 0),
            (InvokeMode::Blocking, 1, 0),
            (InvokeMode::Blocking, 0, 1),
        ] {
            let mut words = canonical;
            words[1] = CapInvokeControl::new(
                LAUNCH_AUTHORITY_OPERATION_NARROW_SYSTEM,
                mode,
                inline,
                attachments,
            )
            .unwrap()
            .raw();
            assert!(
                decode_request(KernelCall::CapInvoke as u64, TrapRequestWords { words }).is_err()
            );
        }
    }

    #[test]
    fn request_decoder_rejects_dirty_inline_and_epoch_bits() {
        let target = RawHandle::new(0, 1, HandleType::Endpoint).unwrap();
        let control = CapInvokeControl::new(OperationId(0), InvokeMode::Send, 0, 0).unwrap();
        assert_eq!(
            decode_request(
                KernelCall::CapInvoke as u64,
                TrapRequestWords {
                    words: [target.raw(), control.raw(), 1, 0, 1, 0, 0],
                }
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            decode_request(
                KernelCall::CapInvoke as u64,
                TrapRequestWords {
                    words: [target.raw(), control.raw(), 1, 1 << 32, 0, 0, 0],
                }
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn request_decoder_enforces_kernel_intrinsic_operation_shapes() {
        let authority = RawHandle::new(1, 2, HandleType::LaunchAuthority).unwrap();
        let permit = RawHandle::new(2, 3, HandleType::StartPermit).unwrap();
        let descriptor = RawHandle::new(3, 4, HandleType::Buffer).unwrap();

        let prepare = CapInvokeControl::new(
            LAUNCH_AUTHORITY_OPERATION_START_PREPARE,
            InvokeMode::Blocking,
            0,
            1,
        )
        .unwrap();
        assert!(matches!(
            decode_request(
                KernelCall::CapInvoke as u64,
                TrapRequestWords {
                    words: [
                        authority.raw(),
                        prepare.raw(),
                        100,
                        5,
                        0,
                        0,
                        descriptor.raw()
                    ],
                },
            ),
            Ok(DecodedKernelRequest::CapInvoke(_))
        ));

        let stage = CapInvokeControl::new(
            START_PERMIT_OPERATION_STAGE_HANDLES,
            InvokeMode::Blocking,
            0,
            2,
        )
        .unwrap();
        assert!(matches!(
            decode_request(
                KernelCall::CapInvoke as u64,
                TrapRequestWords {
                    words: [permit.raw(), stage.raw(), 100, 5, 0, 0, descriptor.raw()],
                },
            ),
            Ok(DecodedKernelRequest::CapInvoke(_))
        ));

        let commit =
            CapInvokeControl::new(START_PERMIT_OPERATION_COMMIT, InvokeMode::Blocking, 0, 0)
                .unwrap();
        assert!(matches!(
            decode_request(
                KernelCall::CapInvoke as u64,
                TrapRequestWords {
                    words: [permit.raw(), commit.raw(), 100, 5, 0, 0, 0],
                },
            ),
            Ok(DecodedKernelRequest::CapInvoke(_))
        ));

        for words in [
            // StartPrepare must declare its single attachment in control.
            [
                authority.raw(),
                CapInvokeControl::new(
                    LAUNCH_AUTHORITY_OPERATION_START_PREPARE,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap()
                .raw(),
                100,
                5,
                0,
                0,
                descriptor.raw(),
            ],
            // StartStageHandles cannot advertise an empty attachment set.
            [
                permit.raw(),
                CapInvokeControl::new(
                    START_PERMIT_OPERATION_STAGE_HANDLES,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap()
                .raw(),
                100,
                5,
                0,
                0,
                descriptor.raw(),
            ],
            // StartCommit requires a finite BootMonotonic epoch.
            [permit.raw(), commit.raw(), 100, 0, 0, 0, 0],
            // StartCommit never accepts a descriptor.
            [permit.raw(), commit.raw(), 100, 5, 0, 0, descriptor.raw()],
        ] {
            assert_eq!(
                decode_request(KernelCall::CapInvoke as u64, TrapRequestWords { words }),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[test]
    fn acquire_target_process_has_one_canonical_permit_request_and_no_self_grant() {
        assert_eq!(PROCESS_KNOWN_RIGHTS, 3);
        assert_eq!(PROCESS_KNOWN_RIGHTS & PROCESS_RIGHT_COORDINATE_RECLAIM, 0);
        assert_eq!(PROCESS_KNOWN_RIGHTS & PROCESS_RIGHT_CREATE_BYTE_CHANNEL, 0);
        let permit = RawHandle::new(12, 3, HandleType::StartPermit).unwrap();
        let control = CapInvokeControl::new(
            START_PERMIT_OPERATION_ACQUIRE_TARGET_PROCESS,
            InvokeMode::Blocking,
            0,
            0,
        )
        .unwrap();
        let canonical = [permit.raw(), control.raw(), 100, 7, 0, 0, 0];
        assert!(decode_request(
            KernelCall::CapInvoke as u64,
            TrapRequestWords { words: canonical }
        )
        .is_ok());
        for field in [1, 3, 4, 5, 6] {
            let mut invalid = canonical;
            invalid[field] = match field {
                1 => CapInvokeControl::new(
                    START_PERMIT_OPERATION_ACQUIRE_TARGET_PROCESS,
                    InvokeMode::Blocking,
                    1,
                    0,
                )
                .unwrap()
                .raw(),
                3 => 0,
                6 => RawHandle::new(1, 1, HandleType::Buffer).unwrap().raw(),
                _ => 1,
            };
            assert_eq!(
                decode_request(
                    KernelCall::CapInvoke as u64,
                    TrapRequestWords { words: invalid }
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        for (mode, attachments) in [
            (InvokeMode::Start, 0),
            (InvokeMode::Send, 0),
            (InvokeMode::Blocking, 1),
        ] {
            let mut invalid = canonical;
            invalid[1] = CapInvokeControl::new(
                START_PERMIT_OPERATION_ACQUIRE_TARGET_PROCESS,
                mode,
                0,
                attachments,
            )
            .unwrap()
            .raw();
            assert_eq!(
                decode_request(
                    KernelCall::CapInvoke as u64,
                    TrapRequestWords { words: invalid }
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[test]
    fn process_self_stage_has_one_canonical_start_permit_transport_shape() {
        let permit = RawHandle::new(2, 3, HandleType::StartPermit).unwrap();
        let descriptor = RawHandle::new(3, 4, HandleType::Buffer).unwrap();
        let control = CapInvokeControl::new(
            START_PERMIT_OPERATION_STAGE_PROCESS_SELF,
            InvokeMode::Blocking,
            0,
            0,
        )
        .unwrap();
        let canonical = [permit.raw(), control.raw(), 100, 5, 0, 0, descriptor.raw()];
        assert!(matches!(
            decode_request(
                KernelCall::CapInvoke as u64,
                TrapRequestWords { words: canonical }
            ),
            Ok(DecodedKernelRequest::CapInvoke(_))
        ));

        for words in [
            [permit.raw(), control.raw(), 100, 0, 0, 0, descriptor.raw()],
            [
                permit.raw(),
                control.raw(),
                100,
                5,
                0,
                0,
                RawHandle::INVALID.raw(),
            ],
            [permit.raw(), control.raw(), 100, 5, 1, 0, descriptor.raw()],
            [permit.raw(), control.raw(), 100, 5, 0, 1, descriptor.raw()],
            [
                permit.raw(),
                CapInvokeControl::new(
                    START_PERMIT_OPERATION_STAGE_PROCESS_SELF,
                    InvokeMode::Send,
                    0,
                    0,
                )
                .unwrap()
                .raw(),
                100,
                5,
                0,
                0,
                descriptor.raw(),
            ],
            [
                permit.raw(),
                CapInvokeControl::new(
                    START_PERMIT_OPERATION_STAGE_PROCESS_SELF,
                    InvokeMode::Blocking,
                    1,
                    0,
                )
                .unwrap()
                .raw(),
                100,
                5,
                0,
                0,
                descriptor.raw(),
            ],
            [
                permit.raw(),
                CapInvokeControl::new(
                    START_PERMIT_OPERATION_STAGE_PROCESS_SELF,
                    InvokeMode::Blocking,
                    0,
                    1,
                )
                .unwrap()
                .raw(),
                100,
                5,
                0,
                0,
                descriptor.raw(),
            ],
        ] {
            assert_eq!(
                decode_request(KernelCall::CapInvoke as u64, TrapRequestWords { words }),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        let non_buffer = RawHandle::new(5, 2, HandleType::File).unwrap();
        assert_eq!(
            decode_request(
                KernelCall::CapInvoke as u64,
                TrapRequestWords {
                    words: [permit.raw(), control.raw(), 100, 5, 0, 0, non_buffer.raw()]
                },
            ),
            Err(KernelStatus::WrongHandleType)
        );
    }

    #[test]
    fn request_decoder_enforces_process_control_snapshot_shape() {
        let process = RawHandle::new(4, 9, HandleType::Process).unwrap();
        let control = CapInvokeControl::new(
            PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
            InvokeMode::Blocking,
            2,
            0,
        )
        .unwrap();
        assert_eq!(
            decode_request(
                KernelCall::CapInvoke as u64,
                TrapRequestWords {
                    words: [process.raw(), control.raw(), 120, 7, 0x4000, 48, 0],
                },
            ),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: process,
                control,
                deadline: AbsoluteDeadline::new(120, 7),
                inline_words: [0x4000, 48],
                descriptor: RawHandle::INVALID,
            }))
        );

        for words in [
            [process.raw(), control.raw(), 120, 0, 0x4000, 48, 0],
            [process.raw(), control.raw(), 120, 7, 0, 48, 0],
            [process.raw(), control.raw(), 120, 7, 0x4000, 0, 0],
            [
                process.raw(),
                control.raw(),
                120,
                7,
                0x4000,
                PROCESS_CONTROL_BUFFER_MAX_BYTES + 1,
                0,
            ],
            [process.raw(), control.raw(), 120, 7, u64::MAX - 7, 8, 0],
        ] {
            assert_eq!(
                decode_request(KernelCall::CapInvoke as u64, TrapRequestWords { words }),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[test]
    fn request_decoder_enforces_boot_memory_import_window_shape() {
        let handoff = RawHandle::new(7, 3, HandleType::BootMemoryHandoff).unwrap();
        let descriptor = RawHandle::new(8, 3, HandleType::Buffer).unwrap();
        let describe = CapInvokeControl::new(
            BOOT_MEMORY_HANDOFF_OPERATION_IMPORT_WINDOW_DESCRIBE,
            InvokeMode::Blocking,
            0,
            0,
        )
        .unwrap();
        assert!(matches!(
            decode_request(
                KernelCall::CapInvoke as u64,
                TrapRequestWords {
                    words: [handoff.raw(), describe.raw(), 0, 0, 0, 0, 0],
                },
            ),
            Ok(DecodedKernelRequest::CapInvoke(_))
        ));

        for words in [
            [handoff.raw(), describe.raw(), 1, 0, 0, 0, 0],
            [
                handoff.raw(),
                CapInvokeControl::new(
                    BOOT_MEMORY_HANDOFF_OPERATION_IMPORT_WINDOW_DESCRIBE,
                    InvokeMode::Blocking,
                    1,
                    0,
                )
                .unwrap()
                .raw(),
                0,
                0,
                0,
                0,
                0,
            ],
            [handoff.raw(), describe.raw(), 0, 0, 0, 0, descriptor.raw()],
        ] {
            assert_eq!(
                decode_request(KernelCall::CapInvoke as u64, TrapRequestWords { words },),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[test]
    fn request_decoder_enforces_memory_control_register_shape() {
        let control = RawHandle::new(7, 3, HandleType::MemoryControl).unwrap();
        let descriptor = RawHandle::new(8, 3, HandleType::Buffer).unwrap();
        for operation in [
            MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT,
            MEMORY_CONTROL_OPERATION_CANCEL_DEVICE_LAYOUT,
            MEMORY_CONTROL_OPERATION_OBSERVE_DEVICE_LAYOUT,
            MEMORY_CONTROL_OPERATION_ACKNOWLEDGE_DEVICE_LAYOUT_RELEASE,
        ] {
            let invoke = CapInvokeControl::new(operation, InvokeMode::Blocking, 0, 0).unwrap();
            let canonical = [control.raw(), invoke.raw(), 100, 7, 0, 0, descriptor.raw()];
            assert!(matches!(
                decode_request(
                    KernelCall::CapInvoke as u64,
                    TrapRequestWords { words: canonical },
                ),
                Ok(DecodedKernelRequest::CapInvoke(_))
            ));
            for malformed in [
                [control.raw(), invoke.raw(), 100, 0, 0, 0, descriptor.raw()],
                [control.raw(), invoke.raw(), 100, 7, 0, 0, 0],
                [
                    control.raw(),
                    CapInvokeControl::new(operation, InvokeMode::Blocking, 1, 0)
                        .unwrap()
                        .raw(),
                    100,
                    7,
                    1,
                    0,
                    descriptor.raw(),
                ],
                [
                    control.raw(),
                    CapInvokeControl::new(operation, InvokeMode::Blocking, 0, 1)
                        .unwrap()
                        .raw(),
                    100,
                    7,
                    0,
                    0,
                    descriptor.raw(),
                ],
            ] {
                assert_eq!(
                    decode_request(
                        KernelCall::CapInvoke as u64,
                        TrapRequestWords { words: malformed },
                    ),
                    Err(KernelStatus::InvalidDescriptor)
                );
            }
        }

        // Unknown operation remains a provider-level UnsupportedOperation decision; the shared
        // register decoder only owns exact shapes for the four v1 operations.
        let unknown = CapInvokeControl::new(OperationId(5), InvokeMode::Blocking, 0, 0).unwrap();
        assert!(matches!(
            decode_request(
                KernelCall::CapInvoke as u64,
                TrapRequestWords {
                    words: [control.raw(), unknown.raw(), 100, 7, 0, 0, descriptor.raw(),],
                },
            ),
            Ok(DecodedKernelRequest::CapInvoke(_))
        ));
    }

    #[test]
    fn meta_operations_require_their_canonical_shape() {
        let target = RawHandle::new(3, 4, HandleType::Endpoint).unwrap();
        let buffer = RawHandle::new(5, 6, HandleType::Buffer).unwrap();
        let close =
            CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0).unwrap();
        assert!(matches!(
            decode_request(
                KernelCall::CapInvoke as u64,
                TrapRequestWords {
                    words: [target.raw(), close.raw(), 0, 0, 0, 0, 0],
                }
            ),
            Ok(DecodedKernelRequest::CapInvoke(_))
        ));
        assert_eq!(
            decode_request(
                KernelCall::CapInvoke as u64,
                TrapRequestWords {
                    words: [target.raw(), close.raw(), 1, 0, 0, 0, 0],
                }
            ),
            Err(KernelStatus::InvalidDescriptor)
        );

        let restrict =
            CapInvokeControl::new(META_OPERATION_RESTRICT, InvokeMode::Blocking, 0, 0).unwrap();
        assert!(matches!(
            decode_request(
                KernelCall::CapInvoke as u64,
                TrapRequestWords {
                    words: [target.raw(), restrict.raw(), 0, 0, 0, 0, buffer.raw()],
                }
            ),
            Ok(DecodedKernelRequest::CapInvoke(_))
        ));
        assert_eq!(
            decode_request(
                KernelCall::CapInvoke as u64,
                TrapRequestWords {
                    words: [target.raw(), restrict.raw(), 0, 0, 0, 0, 0],
                }
            ),
            Err(KernelStatus::InvalidDescriptor)
        );

        let duplicate =
            CapInvokeControl::new(META_OPERATION_DUPLICATE, InvokeMode::Start, 0, 0).unwrap();
        assert_eq!(
            decode_request(
                KernelCall::CapInvoke as u64,
                TrapRequestWords {
                    words: [target.raw(), duplicate.raw(), 0, 0, 0, 0, buffer.raw()],
                }
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn grant_restriction_rejects_reserved_bytes() {
        let canonical = GrantRestriction {
            rights: 7,
            deadline_ticks: 100,
            operation_budget_ceiling: 12,
            deadline_epoch: 3,
            delegation_depth: 1,
            reserved: [0; 3],
        };
        assert!(canonical.is_well_formed());
        assert!(!GrantRestriction {
            reserved: [0, 1, 0],
            ..canonical
        }
        .is_well_formed());
    }

    #[test]
    fn request_decoder_requires_typed_wait_buffer() {
        let control = WaitControlWord::new(WaitOperation::WaitMany, 1).unwrap();
        let wrong = RawHandle::new(1, 1, HandleType::Endpoint).unwrap();
        assert_eq!(
            decode_request(
                KernelCall::WaitControl as u64,
                TrapRequestWords {
                    words: [control.raw(), 10, 1, 0, 0, 0, wrong.raw()],
                }
            ),
            Err(KernelStatus::WrongHandleType)
        );
        let buffer = RawHandle::new(1, 1, HandleType::Buffer).unwrap();
        assert!(matches!(
            decode_request(
                KernelCall::WaitControl as u64,
                TrapRequestWords {
                    words: [control.raw(), 10, 1, 0, 0, 0, buffer.raw()],
                }
            ),
            Ok(DecodedKernelRequest::WaitControl(_))
        ));
    }

    #[test]
    fn request_decoder_accepts_only_the_canonical_inline_wait_one_shape() {
        let control = WaitControlWord::new(WaitOperation::WaitOne, 0).unwrap();
        let target = RawHandle::new(7, 3, HandleType::StartPermit).unwrap();
        let words = TrapRequestWords {
            words: [control.raw(), 100, 4, target.raw(), 3, 9, 0],
        };
        assert_eq!(
            decode_request(KernelCall::WaitControl as u64, words),
            Ok(DecodedKernelRequest::WaitControl(WaitControlRequest {
                control,
                deadline: AbsoluteDeadline::new(100, 4),
                arguments: WaitArguments::One {
                    target,
                    interests: 3,
                    expected: 9,
                },
            }))
        );

        for invalid in [
            TrapRequestWords {
                words: [
                    WaitControlWord::new(WaitOperation::WaitOne, 1)
                        .unwrap()
                        .raw(),
                    100,
                    4,
                    target.raw(),
                    3,
                    9,
                    0,
                ],
            },
            TrapRequestWords {
                words: [control.raw(), 100, 4, target.raw(), 0, 9, 0],
            },
            TrapRequestWords {
                words: [control.raw(), 100, 4, target.raw(), 1 << 32, 9, 0],
            },
            TrapRequestWords {
                words: [control.raw(), 100, 4, target.raw(), 3, 9, 1],
            },
        ] {
            assert_eq!(
                decode_request(KernelCall::WaitControl as u64, invalid),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        assert_eq!(
            decode_request(
                KernelCall::WaitControl as u64,
                TrapRequestWords {
                    words: [control.raw(), 100, 4, 0, 3, 9, 0],
                }
            ),
            Err(KernelStatus::InvalidHandle)
        );
    }

    #[test]
    fn wait_observation_word_round_trips_both_exact_halves() {
        let word = pack_wait_observation(7, 0x8000_0003);
        assert_eq!(word, 0x8000_0003_0000_0007);
        assert_eq!(unpack_wait_observation(word), (7, 0x8000_0003));
    }

    #[test]
    fn request_decoder_checks_atomic_and_current_execution_shapes() {
        let wake = WaitControlWord::new(WaitOperation::AtomicWakeN, 0).unwrap();
        assert_eq!(
            decode_request(
                KernelCall::WaitControl as u64,
                TrapRequestWords {
                    words: [wake.raw(), 10, 1, 0x1000, 0, 8, 0],
                }
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            decode_request(
                KernelCall::CurrentExecution as u64,
                TrapRequestWords {
                    words: [CurrentExecutionOperation::Yield as u64, 0, 0, 0, 0, 0, 1],
                }
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let digest_words = [
            CurrentExecutionOperation::BootRootReady as u64,
            0x0807_0605_0403_0201,
            0x100f_0e0d_0c0b_0a09,
            0x1817_1615_1413_1211,
            0x201f_1e1d_1c1b_1a19,
            0,
            0,
        ];
        assert_eq!(
            decode_request(
                KernelCall::CurrentExecution as u64,
                TrapRequestWords {
                    words: digest_words,
                }
            ),
            Ok(DecodedKernelRequest::CurrentExecution(
                CurrentExecutionRequest::BootRootReady {
                    ready_contract_digest: [
                        1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21,
                        22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32,
                    ],
                }
            ))
        );
        assert_eq!(
            decode_request(
                KernelCall::CurrentExecution as u64,
                TrapRequestWords {
                    words: [
                        CurrentExecutionOperation::BootRootReady as u64,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                    ],
                }
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut dirty_ready = digest_words;
        dirty_ready[6] = 1;
        assert_eq!(
            decode_request(
                KernelCall::CurrentExecution as u64,
                TrapRequestWords { words: dirty_ready },
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let failed_words = [
            CurrentExecutionOperation::BootRootReadyFailed as u64,
            0x4455,
            0x0807_0605_0403_0201,
            0x100f_0e0d_0c0b_0a09,
            0x1817_1615_1413_1211,
            0x201f_1e1d_1c1b_1a19,
            0,
        ];
        assert_eq!(
            decode_request(
                KernelCall::CurrentExecution as u64,
                TrapRequestWords {
                    words: failed_words,
                }
            ),
            Ok(DecodedKernelRequest::CurrentExecution(
                CurrentExecutionRequest::BootRootReadyFailed {
                    status: 0x4455,
                    mm_stage: None,
                    failure_digest: [
                        1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21,
                        22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32,
                    ],
                }
            ))
        );
        let mut dirty_failed = failed_words;
        dirty_failed[1] |= 6u64 << 32;
        assert_eq!(
            decode_request(
                KernelCall::CurrentExecution as u64,
                TrapRequestWords {
                    words: dirty_failed,
                }
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut mm_failed = failed_words;
        mm_failed[1] = KernelStatus::ResourceExhausted as u64
            | ((MmInitializationFailureStage::CandidateRegistryBuild as u64) << 32);
        assert_eq!(
            decode_request(
                KernelCall::CurrentExecution as u64,
                TrapRequestWords { words: mm_failed },
            ),
            Ok(DecodedKernelRequest::CurrentExecution(
                CurrentExecutionRequest::BootRootReadyFailed {
                    status: KernelStatus::ResourceExhausted as u32,
                    mm_stage: Some(MmInitializationFailureStage::CandidateRegistryBuild),
                    failure_digest: [
                        1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21,
                        22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32,
                    ],
                }
            ))
        );
        mm_failed[1] = (MmInitializationFailureStage::EntryContract as u64) << 32;
        assert_eq!(
            decode_request(
                KernelCall::CurrentExecution as u64,
                TrapRequestWords { words: mm_failed },
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut zero_failed = failed_words;
        zero_failed[2..6].fill(0);
        assert_eq!(
            decode_request(
                KernelCall::CurrentExecution as u64,
                TrapRequestWords { words: zero_failed }
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            decode_request(99, TrapRequestWords { words: [0; 7] }),
            Err(KernelStatus::UnknownKernelCall)
        );
    }

    #[test]
    fn endpoint_receive_requires_the_canonical_copyout_shape() {
        let endpoint = RawHandle::new(7, 3, HandleType::Endpoint).unwrap();
        let control =
            CapInvokeControl::new(ENDPOINT_OPERATION_RECEIVE, InvokeMode::Receive, 2, 0).unwrap();
        let canonical = TrapRequestWords {
            words: [
                endpoint.raw(),
                control.raw(),
                100,
                4,
                0x4000,
                RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64,
                0,
            ],
        };
        assert!(matches!(
            decode_request(KernelCall::CapInvoke as u64, canonical),
            Ok(DecodedKernelRequest::CapInvoke(_))
        ));

        let wrong_operation =
            CapInvokeControl::new(OperationId(1), InvokeMode::Receive, 2, 0).unwrap();
        let mut invalid = canonical;
        invalid.words[1] = wrong_operation.raw();
        assert_eq!(
            decode_request(KernelCall::CapInvoke as u64, invalid),
            Err(KernelStatus::InvalidDescriptor)
        );
        for (index, value) in [
            (3, 0),
            (4, 0),
            (5, (RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES - 1) as u64),
            (5, (RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES + 1) as u64),
        ] {
            let mut invalid = canonical;
            invalid.words[index] = value;
            assert_eq!(
                decode_request(KernelCall::CapInvoke as u64, invalid),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[test]
    fn endpoint_fault_receive_requires_zero_deadline_and_exact_envelope_copyout() {
        let endpoint = RawHandle::new(7, 3, HandleType::Endpoint).unwrap();
        let control =
            CapInvokeControl::new(ENDPOINT_OPERATION_FAULT_RECEIVE, InvokeMode::Receive, 2, 0)
                .unwrap();
        let canonical = TrapRequestWords {
            words: [endpoint.raw(), control.raw(), 0, 0, 0x4000, 192, 0],
        };
        assert!(matches!(
            decode_request(KernelCall::CapInvoke as u64, canonical),
            Ok(DecodedKernelRequest::CapInvoke(_))
        ));
        let invalidations: [fn(&mut [u64; 7]); 5] = [
            |words: &mut [u64; 7]| words[2] = 1,
            |words: &mut [u64; 7]| words[4] = 0,
            |words: &mut [u64; 7]| words[5] = 191,
            |words: &mut [u64; 7]| words[4] = u64::MAX,
            |words: &mut [u64; 7]| {
                words[6] = RawHandle::new(4, 9, HandleType::Buffer).unwrap().raw()
            },
        ];
        for invalidation in invalidations {
            let mut invalid = canonical;
            invalidation(&mut invalid.words);
            assert_eq!(
                decode_request(KernelCall::CapInvoke as u64, invalid),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[test]
    fn endpoint_fault_reply_requires_blocking_zero_deadline_and_buffer_snapshot() {
        let endpoint = RawHandle::new(7, 3, HandleType::Endpoint).unwrap();
        let descriptor = RawHandle::new(4, 9, HandleType::Buffer).unwrap();
        let control =
            CapInvokeControl::new(ENDPOINT_OPERATION_FAULT_REPLY, InvokeMode::Blocking, 0, 0)
                .unwrap();
        let canonical = TrapRequestWords {
            words: [endpoint.raw(), control.raw(), 0, 0, 0, 0, descriptor.raw()],
        };
        assert!(matches!(
            decode_request(KernelCall::CapInvoke as u64, canonical),
            Ok(DecodedKernelRequest::CapInvoke(_))
        ));
        let invalidations: [fn(&mut [u64; 7]); 4] = [
            |words: &mut [u64; 7]| words[2] = 1,
            |words: &mut [u64; 7]| words[4] = 1,
            |words: &mut [u64; 7]| {
                words[1] =
                    CapInvokeControl::new(ENDPOINT_OPERATION_FAULT_REPLY, InvokeMode::Receive, 0, 0)
                        .unwrap()
                        .raw()
            },
            |words: &mut [u64; 7]| words[6] = 0,
        ];
        for invalidation in invalidations {
            let mut invalid = canonical;
            invalidation(&mut invalid.words);
            assert_eq!(
                decode_request(KernelCall::CapInvoke as u64, invalid),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[test]
    fn native_ipc_intrinsics_have_one_canonical_wire_shape() {
        let endpoint = RawHandle::new(1, 3, HandleType::Endpoint).unwrap();
        let invocation = RawHandle::new(2, 5, HandleType::Invocation).unwrap();
        let reply = RawHandle::new(3, 7, HandleType::Reply).unwrap();
        let descriptor = RawHandle::new(4, 9, HandleType::Buffer).unwrap();

        for mode in [InvokeMode::Start, InvokeMode::Send] {
            let request = TrapRequestWords {
                words: [
                    endpoint.raw(),
                    CapInvokeControl::new(OperationId(7), mode, 2, 1)
                        .unwrap()
                        .raw(),
                    100,
                    11,
                    13,
                    17,
                    descriptor.raw(),
                ],
            };
            assert!(matches!(
                decode_request(KernelCall::CapInvoke as u64, request),
                Ok(DecodedKernelRequest::CapInvoke(_))
            ));
        }

        let cancel = TrapRequestWords {
            words: [
                invocation.raw(),
                CapInvokeControl::new(INVOCATION_OPERATION_CANCEL, InvokeMode::Blocking, 0, 0)
                    .unwrap()
                    .raw(),
                0,
                0,
                0,
                0,
                0,
            ],
        };
        assert!(matches!(
            decode_request(KernelCall::CapInvoke as u64, cancel),
            Ok(DecodedKernelRequest::CapInvoke(_))
        ));

        let take = TrapRequestWords {
            words: [
                invocation.raw(),
                CapInvokeControl::new(INVOCATION_OPERATION_TAKE_RESULT, InvokeMode::Receive, 2, 0)
                    .unwrap()
                    .raw(),
                0,
                0,
                0x8000,
                INVOCATION_RESULT_ENVELOPE_MAX_BYTES as u64,
                0,
            ],
        };
        assert!(matches!(
            decode_request(KernelCall::CapInvoke as u64, take),
            Ok(DecodedKernelRequest::CapInvoke(_))
        ));

        let reply_commit = TrapRequestWords {
            words: [
                reply.raw(),
                CapInvokeControl::new(REPLY_OPERATION_COMMIT, InvokeMode::Blocking, 2, 1)
                    .unwrap()
                    .raw(),
                u32::MAX as u64,
                0,
                19,
                23,
                descriptor.raw(),
            ],
        };
        assert!(matches!(
            decode_request(KernelCall::CapInvoke as u64, reply_commit),
            Ok(DecodedKernelRequest::CapInvoke(_))
        ));

        for mut invalid in [
            {
                let mut words = cancel;
                words.words[2] = 1;
                words
            },
            {
                let mut words = take;
                words.words[3] = 1;
                words
            },
            {
                let mut words = take;
                words.words[5] = (INVOCATION_RESULT_ENVELOPE_HEADER_BYTES - 1) as u64;
                words
            },
            {
                let mut words = reply_commit;
                words.words[2] = u32::MAX as u64 + 1;
                words
            },
            {
                let mut words = reply_commit;
                words.words[6] = 0;
                words
            },
        ] {
            assert_eq!(
                decode_request(KernelCall::CapInvoke as u64, invalid),
                Err(KernelStatus::InvalidDescriptor)
            );
            invalid.words.fill(0);
        }
    }

    #[test]
    fn received_invocation_envelope_round_trips_and_rejects_forged_identity_bytes() {
        let origin = ReceivedCallerIdentity {
            process_slot: 5,
            process_generation: 7,
            subject_kind: ReceivedSubjectKind::System,
            issuer_kind: ReceivedIssuerKind::Assembler,
            workspace_generation: 1,
            subject_primary: 19,
            subject_role: 17,
            workspace_id: 13,
            package_instance_id: 17,
            issuer_revision: 19,
        };
        let sender = ReceivedCallerIdentity {
            process_slot: 23,
            process_generation: 29,
            subject_kind: ReceivedSubjectKind::User,
            issuer_kind: ReceivedIssuerKind::Assembler,
            workspace_generation: 1,
            subject_primary: 31,
            subject_role: 0,
            workspace_id: 41,
            package_instance_id: 43,
            issuer_revision: 47,
        };
        let attachment = RawHandle::new(47, 53, HandleType::Buffer).unwrap();
        let envelope = ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: true,
            interface_revision: 3,
            operation: OperationId(59),
            inline_count: 2,
            descriptor_word_count: 2,
            attachment_count: 1,
            delegation_depth: 1,
            deadline: AbsoluteDeadline::new(61, 67),
            call_slot: 71,
            call_generation: 73,
            audit_trace_epoch: 79,
            audit_trace_sequence: 83,
            endpoint_slot: 107,
            endpoint_generation: 109,
            endpoint_epoch: 113,
            origin,
            current_sender: sender,
            inline_words: [89, 97],
            descriptor_words: {
                let mut words = [0; MAX_DESCRIPTOR_WORDS as usize];
                words[0] = 101;
                words[1] = 103;
                words
            },
            attachments: {
                let mut handles = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
                handles[0] = attachment;
                handles
            },
        };
        let mut bytes = [0xa5; RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES];
        let len = envelope.encode(&mut bytes).unwrap();
        assert_eq!(
            u32::from_le_bytes(bytes[0..4].try_into().unwrap()),
            3,
            "Native v11 invocation envelope revision is an independent wire value"
        );
        assert_eq!(RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES, 192);
        assert_eq!(RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES, 464);
        assert_eq!(len, RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES + 40);
        assert_eq!(&bytes[64..68], &107u32.to_le_bytes());
        assert_eq!(&bytes[68..72], &109u32.to_le_bytes());
        assert_eq!(&bytes[72..80], &113u64.to_le_bytes());
        assert_eq!(
            ReceivedInvocationEnvelope::decode(&bytes[..len]),
            Ok(envelope)
        );
        assert!(bytes[len..].iter().all(|byte| *byte == 0xa5));

        let mut malformed = bytes;
        malformed[90] = 1;
        assert_eq!(
            ReceivedInvocationEnvelope::decode(&malformed[..len]),
            Err(KernelStatus::InvalidDescriptor)
        );
        malformed = bytes;
        malformed[92..96].fill(0);
        assert_eq!(
            ReceivedInvocationEnvelope::decode(&malformed[..len]),
            Err(KernelStatus::InvalidDescriptor)
        );
        malformed = bytes;
        malformed[68..72].fill(0);
        assert_eq!(
            ReceivedInvocationEnvelope::decode(&malformed[..len]),
            Err(KernelStatus::InvalidDescriptor)
        );
        malformed = bytes;
        malformed[72..80].fill(0);
        assert_eq!(
            ReceivedInvocationEnvelope::decode(&malformed[..len]),
            Err(KernelStatus::InvalidDescriptor)
        );
        malformed = bytes;
        malformed[6] |= 1 << 7;
        assert_eq!(
            ReceivedInvocationEnvelope::decode(&malformed[..len]),
            Err(KernelStatus::InvalidDescriptor)
        );

        for old_revision in [1u32, 2] {
            malformed = bytes;
            malformed[0..4].copy_from_slice(&old_revision.to_le_bytes());
            assert_eq!(
                ReceivedInvocationEnvelope::decode(&malformed[..len]),
                Err(KernelStatus::InvalidDescriptor),
                "old revision {old_revision}"
            );
        }
    }

    #[test]
    fn system_received_identity_has_exact_56_byte_assembly_and_package_fields() {
        let assembly: u64 = 0xf123_4567_89ab_cdef;
        let package: u64 = 0xe234_5678_9abc_def1;
        let mut bytes = [0u8; ReceivedCallerIdentity::BYTE_LEN];
        bytes[0..4].copy_from_slice(&7u32.to_le_bytes());
        bytes[4..8].copy_from_slice(&11u32.to_le_bytes());
        bytes[8] = 2; // ReceivedSubjectKind::System
        bytes[9] = 0; // ReceivedIssuerKind::Assembler
        bytes[12..16].copy_from_slice(&13u32.to_le_bytes());
        bytes[16..24].copy_from_slice(&assembly.to_le_bytes());
        bytes[24..32].copy_from_slice(&package.to_le_bytes());
        bytes[32..40].copy_from_slice(&0xd345_6789_abcd_ef01u64.to_le_bytes());
        bytes[40..48].copy_from_slice(&package.to_le_bytes());
        bytes[48..56].copy_from_slice(&assembly.to_le_bytes());

        let identity = ReceivedCallerIdentity::from_le_bytes(bytes).unwrap();
        assert_eq!(identity.subject_kind, ReceivedSubjectKind::System);
        assert_eq!(identity.issuer_kind, ReceivedIssuerKind::Assembler);
        assert_eq!(identity.subject_primary, assembly);
        assert_eq!(identity.subject_role, package);
        assert_eq!(identity.package_instance_id, package);
        assert_eq!(identity.issuer_revision, assembly);
        assert_eq!(identity.to_le_bytes(), bytes);

        for (offset, value) in [
            (8, 3), // unknown subject tag
            (9, ReceivedIssuerKind::BootServiceSet as u8),
        ] {
            let mut malformed = bytes;
            malformed[offset] = value;
            assert_eq!(ReceivedCallerIdentity::from_le_bytes(malformed), None);
        }
        let mut assembly_drift = bytes;
        assembly_drift[16] ^= 1;
        assert_eq!(ReceivedCallerIdentity::from_le_bytes(assembly_drift), None);
        let mut issuer_drift = bytes;
        issuer_drift[48] ^= 1;
        assert_eq!(ReceivedCallerIdentity::from_le_bytes(issuer_drift), None);
        let mut package_drift = bytes;
        package_drift[24] ^= 1;
        assert_eq!(ReceivedCallerIdentity::from_le_bytes(package_drift), None);
        let mut common_package_drift = bytes;
        common_package_drift[40] ^= 1;
        assert_eq!(
            ReceivedCallerIdentity::from_le_bytes(common_package_drift),
            None
        );
    }

    #[test]
    fn invocation_result_envelope_keeps_terminal_and_delivery_status_distinct() {
        let first = RawHandle::new(5, 11, HandleType::Buffer).unwrap();
        let second = RawHandle::new(7, 13, HandleType::File).unwrap();
        let delivered = InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status: 17,
            delivery_status: KernelStatus::Success,
            result_attachment_count: 2,
            delivered_attachment_count: 2,
            inline_words: [19, 23],
            attachments: {
                let mut handles = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
                handles[0] = first;
                handles[1] = second;
                handles
            },
        };
        let mut bytes = [0xa5; INVOCATION_RESULT_ENVELOPE_MAX_BYTES];
        let len = delivered.encode(&mut bytes).unwrap();
        assert_eq!(len, INVOCATION_RESULT_ENVELOPE_HEADER_BYTES + 16);
        assert_eq!(
            InvocationResultEnvelope::decode(&bytes[..len]),
            Ok(delivered)
        );
        assert!(bytes[len..].iter().all(|byte| *byte == 0xa5));

        let delivery_failed = InvocationResultEnvelope {
            delivery_status: KernelStatus::OperationDenied,
            delivered_attachment_count: 0,
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
            ..delivered
        };
        let len = delivery_failed.encode(&mut bytes).unwrap();
        assert_eq!(len, INVOCATION_RESULT_ENVELOPE_HEADER_BYTES);
        assert_eq!(
            InvocationResultEnvelope::decode(&bytes[..len]),
            Ok(delivery_failed)
        );

        assert!(!InvocationResultEnvelope {
            transport_status: KernelStatus::Cancelled,
            ..delivered
        }
        .is_well_formed());
        assert!(!InvocationResultEnvelope {
            transport_status: KernelStatus::WouldBlock,
            provider_status: 0,
            result_attachment_count: 0,
            delivered_attachment_count: 0,
            inline_words: [0; MAX_INLINE_WORDS as usize],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
            ..delivered
        }
        .is_well_formed());
        assert!(!InvocationResultEnvelope {
            delivery_status: KernelStatus::OperationDenied,
            delivered_attachment_count: 1,
            ..delivered
        }
        .is_well_formed());
        let mut malformed = bytes;
        malformed[26] = 1;
        assert_eq!(
            InvocationResultEnvelope::decode(&malformed[..len]),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn memory_control_c3_c4_facts_are_fixed_and_factory_operations_are_feature_bound() {
        assert_eq!(C3_MEMORY_CONTROL_INTERFACE_REVISION, 3);
        assert_eq!(C3_MEMORY_CONTROL_INTERFACE_ID, [0x534f_534d_454d_4354, 3]);
        assert_eq!(C3_MEMORY_CONTROL_OPERATION_SET_ID, 0x534f_534d_4354_0003);
        assert_eq!(C3_MEMORY_CONTROL_KNOWN_RIGHTS, 0x3f);
        assert_eq!(C3_MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS, 6);
        assert_eq!(C4_MEMORY_CONTROL_INTERFACE_REVISION, 8);
        assert_eq!(C4_MEMORY_CONTROL_INTERFACE_ID, [0x534f_534d_454d_4354, 4]);
        assert_eq!(C4_MEMORY_CONTROL_OPERATION_SET_ID, 0x534f_534d_4354_0008);
        assert_eq!(C4_MEMORY_CONTROL_KNOWN_RIGHTS, 0x1ff);
        assert_eq!(C4_MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS, 15);
        assert_eq!(
            is_memory_control_operation(OperationId(7)),
            cfg!(feature = "c4-memory-import")
        );
        assert_eq!(is_memory_control_operation(OperationId(8)), cfg!(feature = "c4-memory-import"));
        assert_eq!(is_memory_control_operation(OperationId(9)), cfg!(feature = "c4-memory-import"));
        assert!(!is_memory_control_operation(OperationId(10)));
    }
    #[test]
    fn boot_fault_reply_key_current_execution_has_exact_shape() {
        let source = 0x4000u64;
        let call = decode_request(
            KernelCall::CurrentExecution as u64,
            TrapRequestWords {
                words: [5, source, 0, 0, 0, 0, 0],
            },
        )
        .unwrap();
        assert_eq!(
            call,
            DecodedKernelRequest::CurrentExecution(
                CurrentExecutionRequest::BootInstallFaultReplyKey { source }
            )
        );
        for words in [
            [5, 0, 0, 0, 0, 0, 0],
            [5, u64::MAX - 15, 0, 0, 0, 0, 0],
            [5, source, 1, 0, 0, 0, 0],
        ] {
            assert_eq!(
                decode_request(
                    KernelCall::CurrentExecution as u64,
                    TrapRequestWords { words }
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }
}
