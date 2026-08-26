//! SYSTEM MM 的 generation-local runtime memory-control authority（D127）。
//!
//! `MemoryControl` 与一次性 `BootMemoryHandoff` 是两个对象。materializer 只铸造并把它
//! staging 到 exact MM initial table；在 MM Ready 联合提交前，它始终是 `Prepared`，
//! 不能授权任何运行期 mutation。普通 capability retain/transfer/meta Close 均不能推进
//! 该状态机。

use security::RevocationStamp;
use shared::{
    boot_bundle::MAX_BOOT_ROOTS,
    kernel_abi::{HandleType, KernelStatus, RawHandle},
};

use crate::{
    capability::{HandleTableSnapshotId, ObjectAccess, ObjectRef},
    lifecycle::{
        AddressSpaceId, BootGenerationId, ExecutionSubject, LifecycleEpoch, PermitIssuer,
        RootRoleId, StartFact,
    },
};

const MEMORY_CONTROL_SLOT: u32 = 0;
const MEMORY_CONTROL_REVOCATION_AUTHORITY: u64 = 0x534f_534d_454d_4354;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MemoryControlPhase {
    Vacant,
    Minted,
    Prepared,
    Active,
    Revoking,
    Retired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MemoryControlBinding {
    generation: BootGenerationId,
    root_index: u32,
    mm_role: RootRoleId,
    mm_process: ObjectRef,
    prepared_lifecycle_epoch: LifecycleEpoch,
    address_space: AddressSpaceId,
    registry_digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MemoryControlSlot {
    Vacant {
        next_generation: u32,
    },
    Minted {
        object_generation: u32,
        binding: MemoryControlBinding,
    },
    Prepared {
        object_generation: u32,
        binding: MemoryControlBinding,
        initial_handle_table: HandleTableSnapshotId,
    },
    Active {
        object_generation: u32,
        binding: MemoryControlBinding,
        initial_handle_table: HandleTableSnapshotId,
        start: StartFact,
        control_epoch: u64,
    },
    Revoking {
        object_generation: u32,
        binding: MemoryControlBinding,
        initial_handle_table: HandleTableSnapshotId,
        start: StartFact,
        control_epoch: u64,
    },
    Retired,
}

/// Ready 联合门使用的 effect-free activation plan。它只证明 exact Prepared object、
/// initial table、Live StartFact 与 imported registry 是同一 MM root 的事实。
#[must_use = "a prepared MemoryControl activation must commit in the same Ready mutation gate"]
pub(crate) struct PreparedMemoryControlActivation {
    object: ObjectRef,
    object_generation: u32,
    binding: MemoryControlBinding,
    initial_handle_table: HandleTableSnapshotId,
    start: StartFact,
    control_epoch: u64,
}

impl PreparedMemoryControlActivation {
    pub(crate) const fn expected_fact(&self) -> ActiveMemoryControlFact {
        active_fact(
            self.object,
            self.binding,
            self.initial_handle_table,
            self.start,
            self.control_epoch,
        )
    }
}

/// Effect-free proof that an unstarted MM table owns the exact Prepared control object.
/// The reverse BootStaged table abort performs the reference release; this token verifies that
/// the generation-wide PM termination is not releasing an arbitrary type-20 handle.
#[must_use = "a prepared MemoryControl abort must be consumed after the table abort"]
pub(crate) struct PreparedMemoryControlAbort {
    object: ObjectRef,
    object_generation: u32,
}

/// Exact Active -> Revoking plan used only by the generation-aware MM D90 gate.
#[must_use = "MemoryControl revocation must commit before MM lifecycle freeze"]
pub(crate) struct PreparedMemoryControlRevocation {
    object: ObjectRef,
    object_generation: u32,
    binding: MemoryControlBinding,
    initial_handle_table: HandleTableSnapshotId,
    start: StartFact,
    control_epoch: u64,
}

/// Authority-owned Active observation。它不是 capability；调用机制仍须从 current
/// process table 解析 exact MemoryControl handle，并逐次重查本事实。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ActiveMemoryControlFact {
    object: ObjectRef,
    generation: BootGenerationId,
    root_index: u32,
    mm_role: RootRoleId,
    start: StartFact,
    initial_handle_table: HandleTableSnapshotId,
    registry_digest: [u8; 32],
    control_epoch: u64,
}

impl ActiveMemoryControlFact {
    pub(crate) const fn object(self) -> ObjectRef {
        self.object
    }

    pub(crate) const fn generation(self) -> BootGenerationId {
        self.generation
    }

    pub(crate) const fn root_index(self) -> u32 {
        self.root_index
    }

    pub(crate) const fn mm_role(self) -> RootRoleId {
        self.mm_role
    }

    pub(crate) const fn start(self) -> StartFact {
        self.start
    }

    pub(crate) const fn initial_handle_table(self) -> HandleTableSnapshotId {
        self.initial_handle_table
    }

    pub(crate) const fn registry_digest(self) -> [u8; 32] {
        self.registry_digest
    }

    pub(crate) const fn control_epoch(self) -> u64 {
        self.control_epoch
    }
}

/// M1 保持一个 generation-local control slot；未来 MM replacement 仍必须推进 object
/// generation/ControlEpoch，不能把当前对象原地改绑。
pub struct MemoryControlAuthority {
    slot: MemoryControlSlot,
    last_boot_generation: Option<BootGenerationId>,
}

impl MemoryControlAuthority {
    /// 在空状态构造 generation-local control slot。
    ///
    /// 构造函数公开只为了让 production kernel binary 物理持有该机制；所有状态转换
    /// 仍是 crate-private，只能由受信 boot/ready composite 到达。导出 Rust 类型不会
    /// 产生 Native ABI 调用路径。
    pub const fn new() -> Self {
        Self {
            slot: MemoryControlSlot::Vacant { next_generation: 1 },
            last_boot_generation: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn mint(
        &mut self,
        generation: BootGenerationId,
        root_index: u32,
        mm_role: RootRoleId,
        mm_process: ObjectRef,
        prepared_lifecycle_epoch: LifecycleEpoch,
        address_space: AddressSpaceId,
        registry_digest: [u8; 32],
    ) -> Result<ObjectRef, KernelStatus> {
        if mm_process.kind != HandleType::Process {
            return Err(KernelStatus::WrongHandleType);
        }
        if root_index >= MAX_BOOT_ROOTS as u32
            || mm_process.generation == 0
            || address_space.generation == 0
            || digest_is_zero(&registry_digest)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if self
            .last_boot_generation
            .is_some_and(|previous| generation.raw() <= previous.raw())
        {
            return Err(KernelStatus::StalePermit);
        }
        let object_generation = match self.slot {
            MemoryControlSlot::Vacant { next_generation } => next_generation,
            MemoryControlSlot::Minted { .. }
            | MemoryControlSlot::Prepared { .. }
            | MemoryControlSlot::Active { .. }
            | MemoryControlSlot::Revoking { .. }
            | MemoryControlSlot::Retired => return Err(KernelStatus::ResourceExhausted),
        };
        let object = ObjectRef::new(
            HandleType::MemoryControl,
            MEMORY_CONTROL_SLOT,
            object_generation,
        )
        .expect("MemoryControl only mints a non-zero representable generation");
        self.slot = MemoryControlSlot::Minted {
            object_generation,
            binding: MemoryControlBinding {
                generation,
                root_index,
                mm_role,
                mm_process,
                prepared_lifecycle_epoch,
                address_space,
                registry_digest,
            },
        };
        self.last_boot_generation = Some(generation);
        Ok(object)
    }

    /// BootStaged commit 后的不可失败半段；snapshot 只能来自 exact target table。
    pub(crate) fn commit_initial_table_binding(
        &mut self,
        object: ObjectRef,
        initial_handle_table: HandleTableSnapshotId,
    ) {
        assert_ne!(initial_handle_table.bytes(), [0; 32]);
        let (object_generation, binding) = match self.slot {
            MemoryControlSlot::Minted {
                object_generation,
                binding,
            } if matches_object(object, object_generation) => (object_generation, binding),
            _ => unreachable!("boot staging must bind the exact freshly minted MemoryControl"),
        };
        self.slot = MemoryControlSlot::Prepared {
            object_generation,
            binding,
            initial_handle_table,
        };
    }

    /// D115 Ready composite 的 effect-free前半。Ready gate必须先完成handoff consume、
    /// registry ownership transfer与materializer retirement，才可提交本计划。
    pub(crate) fn preflight_activate(
        &self,
        object: ObjectRef,
        start: StartFact,
        registry_digest: [u8; 32],
    ) -> Result<PreparedMemoryControlActivation, KernelStatus> {
        if digest_is_zero(&registry_digest) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let (object_generation, binding, initial_handle_table) = match self.slot {
            MemoryControlSlot::Prepared {
                object_generation,
                binding,
                initial_handle_table,
            } => (object_generation, binding, initial_handle_table),
            MemoryControlSlot::Active { .. } => return Err(KernelStatus::AlreadyCompleted),
            MemoryControlSlot::Revoking { .. } => return Err(KernelStatus::ProviderDead),
            MemoryControlSlot::Minted { .. } => return Err(KernelStatus::StalePermit),
            MemoryControlSlot::Vacant { .. } | MemoryControlSlot::Retired => {
                return Err(KernelStatus::StaleHandle)
            }
        };
        if !matches_object(object, object_generation)
            || registry_digest != binding.registry_digest
            || start.process != binding.mm_process
            || start.context.process != binding.mm_process
            || start.lifecycle_epoch != binding.prepared_lifecycle_epoch
            || start.address_space != binding.address_space
            || start.context.subject
                != (ExecutionSubject::BootRoot {
                    generation: binding.generation,
                    role: binding.mm_role,
                })
            || start.issuer
                != (PermitIssuer::BootServiceSet {
                    generation: binding.generation,
                })
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedMemoryControlActivation {
            object,
            object_generation,
            binding,
            initial_handle_table,
            start,
            // M1 has one generation-local slot and no in-place MM replacement. The kernel-owned
            // object generation is therefore the unique monotonic control epoch; a future
            // replacement protocol must advance both rather than accepting a caller epoch.
            control_epoch: u64::from(object_generation),
        })
    }

    /// Preflight the only legal pre-activation rollback from an exact unstarted MM root.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn preflight_prepared_abort(
        &self,
        object: ObjectRef,
        generation: BootGenerationId,
        root_index: u32,
        mm_role: RootRoleId,
        mm_process: ObjectRef,
        prepared_lifecycle_epoch: LifecycleEpoch,
        address_space: AddressSpaceId,
        initial_handle_table: HandleTableSnapshotId,
    ) -> Result<PreparedMemoryControlAbort, KernelStatus> {
        let (object_generation, binding, found_table) = match self.slot {
            MemoryControlSlot::Prepared {
                object_generation,
                binding,
                initial_handle_table,
            } => (object_generation, binding, initial_handle_table),
            MemoryControlSlot::Active { .. } | MemoryControlSlot::Revoking { .. } => {
                return Err(KernelStatus::AlreadyCompleted)
            }
            MemoryControlSlot::Minted { .. } => return Err(KernelStatus::StalePermit),
            MemoryControlSlot::Vacant { .. } | MemoryControlSlot::Retired => {
                return Err(KernelStatus::StaleHandle)
            }
        };
        if !matches_object(object, object_generation)
            || binding.generation != generation
            || binding.root_index != root_index
            || binding.mm_role != mm_role
            || binding.mm_process != mm_process
            || binding.prepared_lifecycle_epoch != prepared_lifecycle_epoch
            || binding.address_space != address_space
            || found_table != initial_handle_table
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedMemoryControlAbort {
            object,
            object_generation,
        })
    }

    pub(crate) fn finish_prepared_abort(&self, plan: PreparedMemoryControlAbort) {
        assert_eq!(self.slot, next_vacant(plan.object_generation));
        debug_assert!(matches_object(plan.object, plan.object_generation));
    }

    pub(crate) fn commit_activate(
        &mut self,
        plan: PreparedMemoryControlActivation,
    ) -> ActiveMemoryControlFact {
        match self.slot {
            MemoryControlSlot::Prepared {
                object_generation,
                binding,
                initial_handle_table,
            } if object_generation == plan.object_generation
                && binding == plan.binding
                && initial_handle_table == plan.initial_handle_table
                && matches_object(plan.object, object_generation) => {}
            _ => unreachable!("MemoryControl activation preflight must stay in one Ready gate"),
        }
        self.slot = MemoryControlSlot::Active {
            object_generation: plan.object_generation,
            binding: plan.binding,
            initial_handle_table: plan.initial_handle_table,
            start: plan.start,
            control_epoch: plan.control_epoch,
        };
        active_fact(
            plan.object,
            plan.binding,
            plan.initial_handle_table,
            plan.start,
            plan.control_epoch,
        )
    }

    /// 每个runtime operation使用同一current StartFact重新授权；descriptor中的
    /// AddressSpace identity只是selector，不能替代这个binding。
    pub(crate) fn active_fact(
        &self,
        object: ObjectRef,
        current_start: StartFact,
    ) -> Result<ActiveMemoryControlFact, KernelStatus> {
        match self.slot {
            MemoryControlSlot::Active {
                object_generation,
                binding,
                initial_handle_table,
                start,
                control_epoch,
            } if matches_object(object, object_generation) && current_start == start => Ok(
                active_fact(object, binding, initial_handle_table, start, control_epoch),
            ),
            MemoryControlSlot::Active { .. } => Err(KernelStatus::StalePermit),
            MemoryControlSlot::Prepared { .. } | MemoryControlSlot::Minted { .. } => {
                Err(KernelStatus::WrongState)
            }
            MemoryControlSlot::Revoking { .. } => Err(KernelStatus::ProviderDead),
            MemoryControlSlot::Vacant { .. } | MemoryControlSlot::Retired => {
                Err(KernelStatus::StaleHandle)
            }
        }
    }

    pub(crate) fn preflight_revoke(
        &self,
        object: ObjectRef,
        current_start: StartFact,
    ) -> Result<PreparedMemoryControlRevocation, KernelStatus> {
        match self.slot {
            MemoryControlSlot::Active {
                object_generation,
                binding,
                initial_handle_table,
                start,
                control_epoch,
            } if matches_object(object, object_generation) && current_start == start => {
                Ok(PreparedMemoryControlRevocation {
                    object,
                    object_generation,
                    binding,
                    initial_handle_table,
                    start,
                    control_epoch,
                })
            }
            MemoryControlSlot::Active { .. } => Err(KernelStatus::StalePermit),
            MemoryControlSlot::Revoking { .. } => Err(KernelStatus::AlreadyCompleted),
            MemoryControlSlot::Prepared { .. } | MemoryControlSlot::Minted { .. } => {
                Err(KernelStatus::WrongState)
            }
            MemoryControlSlot::Vacant { .. } | MemoryControlSlot::Retired => {
                Err(KernelStatus::StaleHandle)
            }
        }
    }

    pub(crate) fn commit_begin_revocation(&mut self, plan: PreparedMemoryControlRevocation) {
        match self.slot {
            MemoryControlSlot::Active {
                object_generation,
                binding,
                initial_handle_table,
                start,
                control_epoch,
            } if object_generation == plan.object_generation
                && binding == plan.binding
                && initial_handle_table == plan.initial_handle_table
                && start == plan.start
                && control_epoch == plan.control_epoch
                && matches_object(plan.object, object_generation) => {}
            _ => unreachable!("MemoryControl revocation preflight must remain in one D90 gate"),
        }
        self.slot = MemoryControlSlot::Revoking {
            object_generation: plan.object_generation,
            binding: plan.binding,
            initial_handle_table: plan.initial_handle_table,
            start: plan.start,
            control_epoch: plan.control_epoch,
        };
    }

    pub(crate) const fn phase(&self) -> MemoryControlPhase {
        match self.slot {
            MemoryControlSlot::Vacant { .. } => MemoryControlPhase::Vacant,
            MemoryControlSlot::Minted { .. } => MemoryControlPhase::Minted,
            MemoryControlSlot::Prepared { .. } => MemoryControlPhase::Prepared,
            MemoryControlSlot::Active { .. } => MemoryControlPhase::Active,
            MemoryControlSlot::Revoking { .. } => MemoryControlPhase::Revoking,
            MemoryControlSlot::Retired => MemoryControlPhase::Retired,
        }
    }

    fn current_revocation_for(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        let object_generation = match self.slot {
            MemoryControlSlot::Minted {
                object_generation, ..
            }
            | MemoryControlSlot::Prepared {
                object_generation, ..
            }
            | MemoryControlSlot::Active {
                object_generation, ..
            } => object_generation,
            MemoryControlSlot::Revoking { .. }
            | MemoryControlSlot::Vacant { .. }
            | MemoryControlSlot::Retired => return Err(KernelStatus::StaleHandle),
        };
        if !matches_object(object, object_generation) {
            return Err(if object.kind == HandleType::MemoryControl {
                KernelStatus::StaleHandle
            } else {
                KernelStatus::WrongHandleType
            });
        }
        Ok(RevocationStamp::new(
            MEMORY_CONTROL_REVOCATION_AUTHORITY,
            u64::from(object_generation),
        ))
    }

    fn release_exact(&mut self, object: ObjectRef) {
        self.slot = match self.slot {
            MemoryControlSlot::Minted {
                object_generation, ..
            }
            | MemoryControlSlot::Prepared {
                object_generation, ..
            } if matches_object(object, object_generation) => next_vacant(object_generation),
            MemoryControlSlot::Active {
                object_generation,
                binding,
                initial_handle_table,
                start,
                control_epoch,
            } if matches_object(object, object_generation) => MemoryControlSlot::Revoking {
                object_generation,
                binding,
                initial_handle_table,
                start,
                control_epoch,
            },
            current => current,
        };
    }
}

impl Default for MemoryControlAuthority {
    fn default() -> Self {
        Self::new()
    }
}

impl ObjectAccess for MemoryControlAuthority {
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        self.current_revocation_for(object)
    }

    fn buffer_len(&self, _object: ObjectRef) -> Result<usize, KernelStatus> {
        Err(KernelStatus::WrongHandleType)
    }

    fn read_buffer_exact(
        &self,
        _object: ObjectRef,
        _output: &mut [u8],
    ) -> Result<(), KernelStatus> {
        Err(KernelStatus::WrongHandleType)
    }

    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        self.current_revocation_for(object)?;
        Err(KernelStatus::OperationDenied)
    }

    fn release(&mut self, object: ObjectRef) {
        self.release_exact(object);
    }
}

const fn active_fact(
    object: ObjectRef,
    binding: MemoryControlBinding,
    initial_handle_table: HandleTableSnapshotId,
    start: StartFact,
    control_epoch: u64,
) -> ActiveMemoryControlFact {
    ActiveMemoryControlFact {
        object,
        generation: binding.generation,
        root_index: binding.root_index,
        mm_role: binding.mm_role,
        start,
        initial_handle_table,
        registry_digest: binding.registry_digest,
        control_epoch,
    }
}

fn next_vacant(object_generation: u32) -> MemoryControlSlot {
    if object_generation == RawHandle::GENERATION_MASK as u32 {
        MemoryControlSlot::Retired
    } else {
        MemoryControlSlot::Vacant {
            next_generation: object_generation + 1,
        }
    }
}

fn matches_object(object: ObjectRef, generation: u32) -> bool {
    object.kind == HandleType::MemoryControl
        && object.slot == MEMORY_CONTROL_SLOT
        && object.generation == generation
}

fn digest_is_zero(digest: &[u8; 32]) -> bool {
    digest.iter().all(|byte| *byte == 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        capability::HandleTable,
        lifecycle::{
            BoundExecutionContext, InitialGrantDigest, LaunchOperationId, PackageInstanceId,
            WorkspaceId,
        },
    };

    const REGISTRY: [u8; 32] = [0x5a; 32];
    const ROOT_INDEX: u32 = 1;

    fn boot_identity() -> (
        BootGenerationId,
        RootRoleId,
        ObjectRef,
        LifecycleEpoch,
        AddressSpaceId,
    ) {
        (
            BootGenerationId::new(7).unwrap(),
            RootRoleId::new(2).unwrap(),
            ObjectRef::new(HandleType::Process, 3, 4).unwrap(),
            LifecycleEpoch::new(9).unwrap(),
            AddressSpaceId::new(8, 3).unwrap(),
        )
    }

    fn start_fact(sequence: u64) -> StartFact {
        let (generation, role, process, lifecycle_epoch, address_space) = boot_identity();
        StartFact {
            process,
            thread: ObjectRef::new(HandleType::Thread, 5, 6).unwrap(),
            launch: LaunchOperationId::new(11).unwrap(),
            lifecycle_epoch,
            initial_grant_digest: InitialGrantDigest::from_bytes([0x31; 32]),
            initial_layout_seal_digest: [0x41; 32],
            address_space,
            issuer: PermitIssuer::BootServiceSet { generation },
            context: BoundExecutionContext {
                subject: ExecutionSubject::BootRoot { generation, role },
                workspace: WorkspaceId::new(12).unwrap(),
                package_instance: PackageInstanceId::new(13).unwrap(),
                process,
            },
            abi_revision: shared::kernel_abi::KERNEL_ABI_REVISION,
            start_commit_sequence: sequence,
        }
    }

    fn prepared_authority() -> (MemoryControlAuthority, ObjectRef, HandleTableSnapshotId) {
        let (generation, role, process, lifecycle_epoch, address_space) = boot_identity();
        let mut authority = MemoryControlAuthority::new();
        let object = authority
            .mint(
                generation,
                ROOT_INDEX,
                role,
                process,
                lifecycle_epoch,
                address_space,
                REGISTRY,
            )
            .unwrap();
        let snapshot = HandleTable::<4>::new().snapshot_id();
        authority.commit_initial_table_binding(object, snapshot);
        (authority, object, snapshot)
    }

    #[test]
    fn mint_is_bounded_and_the_prepared_object_is_not_runtime_authority() {
        let (generation, role, process, lifecycle_epoch, address_space) = boot_identity();
        let mut authority = MemoryControlAuthority::new();
        assert_eq!(
            authority.mint(
                generation,
                MAX_BOOT_ROOTS as u32,
                role,
                process,
                lifecycle_epoch,
                address_space,
                REGISTRY,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let (mut authority, object, _) = prepared_authority();
        assert_eq!(authority.phase(), MemoryControlPhase::Prepared);
        assert_eq!(
            authority.active_fact(object, start_fact(1)),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(authority.retain(object), Err(KernelStatus::OperationDenied));
        assert!(authority.current_revocation(object).is_ok());
    }

    #[test]
    fn activation_binds_the_exact_mm_start_registry_and_control_epoch() {
        let (mut authority, object, snapshot) = prepared_authority();
        let start = start_fact(17);
        let mut wrong_start = start;
        wrong_start.start_commit_sequence += 1;
        let mut wrong_binding = start;
        wrong_binding.process =
            ObjectRef::new(HandleType::Process, start.process.slot + 1, 1).unwrap();
        assert!(matches!(
            authority.preflight_activate(object, wrong_binding, REGISTRY),
            Err(KernelStatus::StalePermit)
        ));
        assert!(matches!(
            authority.preflight_activate(object, start, [0x6b; 32]),
            Err(KernelStatus::StalePermit)
        ));
        assert!(matches!(
            authority.preflight_activate(object, start, [0; 32]),
            Err(KernelStatus::InvalidDescriptor)
        ));
        assert_eq!(authority.phase(), MemoryControlPhase::Prepared);

        let plan = authority
            .preflight_activate(object, start, REGISTRY)
            .unwrap();
        let active = authority.commit_activate(plan);
        assert_eq!(authority.phase(), MemoryControlPhase::Active);
        assert_eq!(active.object(), object);
        assert_eq!(active.generation(), BootGenerationId::new(7).unwrap());
        assert_eq!(active.root_index(), ROOT_INDEX);
        assert_eq!(active.mm_role(), RootRoleId::new(2).unwrap());
        assert_eq!(active.start(), start);
        assert_eq!(active.initial_handle_table(), snapshot);
        assert_eq!(active.registry_digest(), REGISTRY);
        assert_eq!(active.control_epoch(), u64::from(object.generation));
        assert_eq!(authority.active_fact(object, start), Ok(active));
        assert_eq!(
            authority.active_fact(object, wrong_start),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn active_release_closes_new_operations_before_later_teardown() {
        let (mut authority, object, _) = prepared_authority();
        let start = start_fact(17);
        let plan = authority
            .preflight_activate(object, start, REGISTRY)
            .unwrap();
        authority.commit_activate(plan);
        let revoke = authority.preflight_revoke(object, start).unwrap();
        authority.commit_begin_revocation(revoke);
        assert_eq!(authority.phase(), MemoryControlPhase::Revoking);
        assert_eq!(
            authority.active_fact(object, start),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(
            authority.current_revocation(object),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn preactivation_abort_advances_object_generation_and_boot_highwater() {
        let (mut authority, object, _) = prepared_authority();
        authority.release(object);
        assert_eq!(authority.phase(), MemoryControlPhase::Vacant);
        let (generation, role, process, lifecycle_epoch, address_space) = boot_identity();
        assert_eq!(
            authority.mint(
                generation,
                ROOT_INDEX,
                role,
                process,
                lifecycle_epoch,
                address_space,
                REGISTRY,
            ),
            Err(KernelStatus::StalePermit)
        );
        let next = authority
            .mint(
                BootGenerationId::new(8).unwrap(),
                ROOT_INDEX,
                role,
                process,
                lifecycle_epoch,
                address_space,
                REGISTRY,
            )
            .unwrap();
        assert_eq!(next.generation, object.generation + 1);
    }
}
