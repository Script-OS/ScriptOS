//! SYSTEM MM 的 boot memory handoff 线性对象。
//!
//! 对象先绑定 exact boot root 与 materializer registry，再随 signed InitialHandlePlan
//! 进入 MM 的不可见 BootStaged table；table snapshot 固定后才成为 Prepared。MM 的
//! StartCommit 不预留或猜测全局 sequence，而是在同一 mutation gate 内用刚形成的
//! [`StartFact`] 把 Prepared 原子推进为 Armed。普通 capability 路径不能 retain、复制、
//! 委托、Borrow 或消费该对象。

use security::RevocationStamp;
use shared::kernel_abi::{HandleType, KernelStatus, RawHandle};

use crate::{
    boot_machine_facets::BootMachineFacetAuthority,
    capability::{HandleTableSnapshotId, ObjectAccess, ObjectRef},
    lifecycle::{
        BootGenerationId, ExecutionSubject, LifecycleEpoch, PermitIssuer, RootRoleId, StartFact,
    },
};

const HANDOFF_SLOT: u32 = 0;
const HANDOFF_REVOCATION_AUTHORITY: u64 = 0x534f_5342_4d48_4f46;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootMemoryHandoffPhase {
    Vacant,
    Minted,
    Prepared,
    Armed,
    Retired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HandoffBinding {
    generation: BootGenerationId,
    mm_role: RootRoleId,
    mm_process: ObjectRef,
    prepared_lifecycle_epoch: LifecycleEpoch,
    registry_snapshot_digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HandoffSlot {
    Vacant {
        next_generation: u32,
    },
    Minted {
        object_generation: u32,
        binding: HandoffBinding,
    },
    Prepared {
        object_generation: u32,
        binding: HandoffBinding,
        initial_handle_table: HandleTableSnapshotId,
    },
    Armed {
        object_generation: u32,
        binding: HandoffBinding,
        initial_handle_table: HandleTableSnapshotId,
        start_commit_sequence: u64,
    },
    Retired,
}

/// StartCommit 前的 effect-free arming 计划。它只固定当前 Prepared generation；实际
/// sequence 仍只能由随后的 lifecycle commit 产生。
#[must_use = "a prepared boot-memory handoff arm must commit in the same mutation gate"]
pub(crate) struct PreparedBootMemoryHandoffArm {
    object: ObjectRef,
    binding: HandoffBinding,
    initial_handle_table: HandleTableSnapshotId,
}

/// M1 只有一个 boot memory handoff slot。generation rollback 会消费唯一 owned
/// reference 并推进 slot generation；耗尽 RawHandle generation 后永久 Retired。
pub(crate) struct BootMemoryHandoffAuthority {
    slot: HandoffSlot,
    last_boot_generation: Option<BootGenerationId>,
}

impl BootMemoryHandoffAuthority {
    pub(crate) const fn new() -> Self {
        Self {
            slot: HandoffSlot::Vacant { next_generation: 1 },
            last_boot_generation: None,
        }
    }

    /// 铸造唯一 producer-owned reference。`initial_handle_table` 此时尚不存在；它只能在
    /// exact capability 已进入 MM 的 BootStaged table 后由
    /// [`Self::commit_initial_table_binding`] 固定。
    pub(crate) fn mint(
        &mut self,
        generation: BootGenerationId,
        mm_role: RootRoleId,
        mm_process: ObjectRef,
        prepared_lifecycle_epoch: LifecycleEpoch,
        registry_snapshot_digest: [u8; 32],
    ) -> Result<ObjectRef, KernelStatus> {
        if mm_process.kind != HandleType::Process {
            return Err(KernelStatus::WrongHandleType);
        }
        if mm_process.generation == 0 {
            return Err(KernelStatus::InvalidHandle);
        }
        if self
            .last_boot_generation
            .is_some_and(|previous| generation.raw() <= previous.raw())
        {
            return Err(KernelStatus::StalePermit);
        }
        if digest_is_zero(&registry_snapshot_digest) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let object_generation = match self.slot {
            HandoffSlot::Vacant { next_generation } => next_generation,
            HandoffSlot::Minted { .. }
            | HandoffSlot::Prepared { .. }
            | HandoffSlot::Armed { .. } => return Err(KernelStatus::ResourceExhausted),
            HandoffSlot::Retired => return Err(KernelStatus::ResourceExhausted),
        };
        let object = ObjectRef::new(
            HandleType::BootMemoryHandoff,
            HANDOFF_SLOT,
            object_generation,
        )
        .expect("the handoff authority only mints non-zero generations");
        self.slot = HandoffSlot::Minted {
            object_generation,
            binding: HandoffBinding {
                generation,
                mm_role,
                mm_process,
                prepared_lifecycle_epoch,
                registry_snapshot_digest,
            },
        };
        self.last_boot_generation = Some(generation);
        Ok(object)
    }

    /// BootStaged table commit 后的不可失败半段。snapshot 由 exact target table 本身计算，
    /// 不是 caller payload；因此这里不提供可失败的外部绑定入口。
    pub(crate) fn commit_initial_table_binding(
        &mut self,
        object: ObjectRef,
        initial_handle_table: HandleTableSnapshotId,
    ) {
        assert_ne!(initial_handle_table.bytes(), [0; 32]);
        let (object_generation, binding) = match self.slot {
            HandoffSlot::Minted {
                object_generation,
                binding,
            } if matches_object(object, object_generation) => (object_generation, binding),
            _ => unreachable!("boot staging must bind the exact freshly minted handoff object"),
        };
        self.slot = HandoffSlot::Prepared {
            object_generation,
            binding,
            initial_handle_table,
        };
    }

    /// StartCommit 前固定 exact draft/snapshot。这里不接受 sequence，因为 successful
    /// StartCommit 之前 sequence 尚不存在。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn preflight_arm(
        &self,
        object: ObjectRef,
        generation: BootGenerationId,
        mm_role: RootRoleId,
        mm_process: ObjectRef,
        prepared_lifecycle_epoch: LifecycleEpoch,
        initial_handle_table: HandleTableSnapshotId,
        registry_snapshot_digest: [u8; 32],
    ) -> Result<PreparedBootMemoryHandoffArm, KernelStatus> {
        let (object_generation, binding, found_table) = match self.slot {
            HandoffSlot::Prepared {
                object_generation,
                binding,
                initial_handle_table,
            } => (object_generation, binding, initial_handle_table),
            HandoffSlot::Armed { .. } => return Err(KernelStatus::AlreadyCompleted),
            HandoffSlot::Minted { .. } => return Err(KernelStatus::StalePermit),
            HandoffSlot::Vacant { .. } | HandoffSlot::Retired => {
                return Err(KernelStatus::StaleHandle)
            }
        };
        if !matches_object(object, object_generation)
            || binding.generation != generation
            || binding.mm_role != mm_role
            || binding.mm_process != mm_process
            || binding.prepared_lifecycle_epoch != prepared_lifecycle_epoch
            || found_table != initial_handle_table
            || binding.registry_snapshot_digest != registry_snapshot_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedBootMemoryHandoffArm {
            object,
            binding,
            initial_handle_table,
        })
    }

    /// Lifecycle StartCommit 形成真实 [`StartFact`] 后的不可失败半段。调用者必须持有同一
    /// lifecycle/materializer/ledger mutation gate；任何不相等都表示 kernel composite
    /// 违反了 preflight 固定的不变量。
    pub(crate) fn commit_arm(&mut self, plan: PreparedBootMemoryHandoffArm, fact: StartFact) {
        let object_generation = match self.slot {
            HandoffSlot::Prepared {
                object_generation,
                binding,
                initial_handle_table,
            } if matches_object(plan.object, object_generation)
                && binding == plan.binding
                && initial_handle_table == plan.initial_handle_table =>
            {
                object_generation
            }
            _ => unreachable!("handoff arm preflight must remain inside one mutation gate"),
        };
        assert_eq!(fact.process, plan.binding.mm_process);
        assert_eq!(fact.context.process, plan.binding.mm_process);
        assert_eq!(fact.lifecycle_epoch, plan.binding.prepared_lifecycle_epoch);
        assert_eq!(
            fact.context.subject,
            ExecutionSubject::BootRoot {
                generation: plan.binding.generation,
                role: plan.binding.mm_role,
            }
        );
        assert_eq!(
            fact.issuer,
            PermitIssuer::BootServiceSet {
                generation: plan.binding.generation,
            }
        );
        assert_ne!(fact.start_commit_sequence, 0);
        self.slot = HandoffSlot::Armed {
            object_generation,
            binding: plan.binding,
            initial_handle_table: plan.initial_handle_table,
            start_commit_sequence: fact.start_commit_sequence,
        };
    }

    /// 重放只接受同一 exact StartFact identity；receipt/capability 不参与该判断。
    pub(crate) fn verify_armed(
        &self,
        object: ObjectRef,
        fact: StartFact,
    ) -> Result<(), KernelStatus> {
        match self.slot {
            HandoffSlot::Armed {
                object_generation,
                binding,
                initial_handle_table: _,
                start_commit_sequence,
            } if matches_object(object, object_generation)
                && fact.process == binding.mm_process
                && fact.context.process == binding.mm_process
                && fact.lifecycle_epoch == binding.prepared_lifecycle_epoch
                && fact.context.subject
                    == (ExecutionSubject::BootRoot {
                        generation: binding.generation,
                        role: binding.mm_role,
                    })
                && fact.issuer
                    == (PermitIssuer::BootServiceSet {
                        generation: binding.generation,
                    })
                && fact.start_commit_sequence == start_commit_sequence =>
            {
                Ok(())
            }
            HandoffSlot::Armed { .. } => Err(KernelStatus::StalePermit),
            HandoffSlot::Minted { .. } | HandoffSlot::Prepared { .. } => {
                Err(KernelStatus::StalePermit)
            }
            HandoffSlot::Vacant { .. } | HandoffSlot::Retired => Err(KernelStatus::StaleHandle),
        }
    }

    pub(crate) const fn phase(&self) -> BootMemoryHandoffPhase {
        match self.slot {
            HandoffSlot::Vacant { .. } => BootMemoryHandoffPhase::Vacant,
            HandoffSlot::Minted { .. } => BootMemoryHandoffPhase::Minted,
            HandoffSlot::Prepared { .. } => BootMemoryHandoffPhase::Prepared,
            HandoffSlot::Armed { .. } => BootMemoryHandoffPhase::Armed,
            HandoffSlot::Retired => BootMemoryHandoffPhase::Retired,
        }
    }

    fn current_revocation_for(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        let object_generation = match self.slot {
            HandoffSlot::Minted {
                object_generation, ..
            }
            | HandoffSlot::Prepared {
                object_generation, ..
            }
            | HandoffSlot::Armed {
                object_generation, ..
            } => object_generation,
            HandoffSlot::Vacant { .. } | HandoffSlot::Retired => {
                return Err(KernelStatus::StaleHandle)
            }
        };
        if !matches_object(object, object_generation) {
            return Err(if object.kind == HandleType::BootMemoryHandoff {
                KernelStatus::StaleHandle
            } else {
                KernelStatus::WrongHandleType
            });
        }
        Ok(RevocationStamp::new(
            HANDOFF_REVOCATION_AUTHORITY,
            u64::from(object_generation),
        ))
    }

    fn release_exact(&mut self, object: ObjectRef) {
        let object_generation = match self.slot {
            HandoffSlot::Minted {
                object_generation, ..
            }
            | HandoffSlot::Prepared {
                object_generation, ..
            }
            | HandoffSlot::Armed {
                object_generation, ..
            } if matches_object(object, object_generation) => object_generation,
            _ => return,
        };
        self.slot = if object_generation == RawHandle::GENERATION_MASK as u32 {
            HandoffSlot::Retired
        } else {
            HandoffSlot::Vacant {
                next_generation: object_generation + 1,
            }
        };
    }
}

impl Default for BootMemoryHandoffAuthority {
    fn default() -> Self {
        Self::new()
    }
}

impl ObjectAccess for BootMemoryHandoffAuthority {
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

/// Boot handle producer/StartCommit 使用的窄 router。handoff object 只到达其专属
/// authority；其它类型继续由既有 typed object composite 解释。
pub(crate) struct BootObjectRouter<'a, O> {
    objects: &'a mut O,
    handoff: &'a mut BootMemoryHandoffAuthority,
    machine_facets: &'a mut BootMachineFacetAuthority,
}

impl<'a, O> BootObjectRouter<'a, O> {
    pub(crate) fn new(
        objects: &'a mut O,
        handoff: &'a mut BootMemoryHandoffAuthority,
        machine_facets: &'a mut BootMachineFacetAuthority,
    ) -> Self {
        Self {
            objects,
            handoff,
            machine_facets,
        }
    }
}

impl<O: ObjectAccess> ObjectAccess for BootObjectRouter<'_, O> {
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        match object.kind {
            HandleType::BootMemoryHandoff => self.handoff.current_revocation(object),
            HandleType::HiveBaseGateway | HandleType::Clock => {
                self.machine_facets.current_revocation(object)
            }
            _ => self.objects.current_revocation(object),
        }
    }

    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
        match object.kind {
            HandleType::BootMemoryHandoff | HandleType::HiveBaseGateway | HandleType::Clock => {
                Err(KernelStatus::WrongHandleType)
            }
            _ => self.objects.buffer_len(object),
        }
    }

    fn read_buffer_exact(&self, object: ObjectRef, output: &mut [u8]) -> Result<(), KernelStatus> {
        match object.kind {
            HandleType::BootMemoryHandoff | HandleType::HiveBaseGateway | HandleType::Clock => {
                Err(KernelStatus::WrongHandleType)
            }
            _ => self.objects.read_buffer_exact(object, output),
        }
    }

    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        match object.kind {
            HandleType::BootMemoryHandoff => self.handoff.retain(object),
            HandleType::HiveBaseGateway | HandleType::Clock => self.machine_facets.retain(object),
            _ => self.objects.retain(object),
        }
    }

    fn release(&mut self, object: ObjectRef) {
        match object.kind {
            HandleType::BootMemoryHandoff => self.handoff.release(object),
            HandleType::HiveBaseGateway | HandleType::Clock => self.machine_facets.release(object),
            _ => self.objects.release(object),
        }
    }
}

fn matches_object(object: ObjectRef, generation: u32) -> bool {
    object.kind == HandleType::BootMemoryHandoff
        && object.slot == HANDOFF_SLOT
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
            AddressSpaceId, BoundExecutionContext, InitialGrantDigest, LaunchOperationId,
            PackageInstanceId, WorkspaceId,
        },
    };

    const REGISTRY: [u8; 32] = [0x5a; 32];

    fn boot_identity() -> (BootGenerationId, RootRoleId, ObjectRef, LifecycleEpoch) {
        (
            BootGenerationId::new(7).unwrap(),
            RootRoleId::new(2).unwrap(),
            ObjectRef::new(HandleType::Process, 3, 4).unwrap(),
            LifecycleEpoch::new(9).unwrap(),
        )
    }

    fn start_fact(sequence: u64) -> StartFact {
        let (generation, role, process, lifecycle_epoch) = boot_identity();
        StartFact {
            process,
            thread: ObjectRef::new(HandleType::Thread, 5, 6).unwrap(),
            launch: LaunchOperationId::new(11).unwrap(),
            lifecycle_epoch,
            initial_grant_digest: InitialGrantDigest::from_bytes([0x31; 32]),
            initial_layout_seal_digest: [0x41; 32],
            address_space: AddressSpaceId::new(8, 3).unwrap(),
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

    fn prepared_authority() -> (BootMemoryHandoffAuthority, ObjectRef, HandleTableSnapshotId) {
        let (generation, role, process, lifecycle_epoch) = boot_identity();
        let mut authority = BootMemoryHandoffAuthority::new();
        let object = authority
            .mint(generation, role, process, lifecycle_epoch, REGISTRY)
            .unwrap();
        let snapshot = HandleTable::<4>::new().snapshot_id();
        authority.commit_initial_table_binding(object, snapshot);
        (authority, object, snapshot)
    }

    #[test]
    fn unarmed_and_wrong_binding_are_rejected_without_mutation() {
        let (authority, object, snapshot) = prepared_authority();
        let (generation, role, process, lifecycle_epoch) = boot_identity();

        assert_eq!(
            authority.verify_armed(object, start_fact(1)),
            Err(KernelStatus::StalePermit)
        );
        assert!(matches!(
            authority.preflight_arm(
                object,
                generation,
                role,
                ObjectRef::new(HandleType::Process, process.slot, process.generation + 1).unwrap(),
                lifecycle_epoch,
                snapshot,
                REGISTRY,
            ),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(authority.phase(), BootMemoryHandoffPhase::Prepared);
    }

    #[test]
    fn actual_start_fact_sequence_is_bound_only_by_commit() {
        let (mut authority, object, snapshot) = prepared_authority();
        let (generation, role, process, lifecycle_epoch) = boot_identity();
        let plan = authority
            .preflight_arm(
                object,
                generation,
                role,
                process,
                lifecycle_epoch,
                snapshot,
                REGISTRY,
            )
            .unwrap();

        assert_eq!(authority.phase(), BootMemoryHandoffPhase::Prepared);
        authority.commit_arm(plan, start_fact(37));
        assert_eq!(authority.phase(), BootMemoryHandoffPhase::Armed);
        assert_eq!(authority.verify_armed(object, start_fact(37)), Ok(()));
        assert_eq!(
            authority.verify_armed(object, start_fact(38)),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn retain_is_denied_and_exact_release_advances_generation() {
        let (generation, role, process, lifecycle_epoch) = boot_identity();
        let mut authority = BootMemoryHandoffAuthority::new();
        let first = authority
            .mint(generation, role, process, lifecycle_epoch, REGISTRY)
            .unwrap();

        assert_eq!(authority.retain(first), Err(KernelStatus::OperationDenied));
        authority.release(first);
        assert_eq!(authority.phase(), BootMemoryHandoffPhase::Vacant);
        assert_eq!(
            authority.mint(generation, role, process, lifecycle_epoch, REGISTRY),
            Err(KernelStatus::StalePermit)
        );
        let second = authority
            .mint(
                BootGenerationId::new(generation.raw() + 1).unwrap(),
                role,
                process,
                lifecycle_epoch,
                REGISTRY,
            )
            .unwrap();
        assert_eq!(second.slot, first.slot);
        assert_eq!(second.generation, first.generation + 1);
        assert_eq!(
            authority.current_revocation(first),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn boot_router_never_sends_handoff_to_generic_objects() {
        struct ExternalObjects {
            retain_calls: u32,
        }

        impl ObjectAccess for ExternalObjects {
            fn current_revocation(
                &self,
                object: ObjectRef,
            ) -> Result<RevocationStamp, KernelStatus> {
                if object.kind == HandleType::Buffer {
                    Ok(RevocationStamp::new(91, 4))
                } else {
                    Err(KernelStatus::WrongHandleType)
                }
            }

            fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
                if object.kind == HandleType::Buffer {
                    Ok(8)
                } else {
                    Err(KernelStatus::WrongHandleType)
                }
            }

            fn read_buffer_exact(
                &self,
                _object: ObjectRef,
                _output: &mut [u8],
            ) -> Result<(), KernelStatus> {
                Ok(())
            }

            fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
                if object.kind == HandleType::Buffer {
                    self.retain_calls += 1;
                    Ok(())
                } else {
                    Err(KernelStatus::WrongHandleType)
                }
            }

            fn release(&mut self, _object: ObjectRef) {}
        }

        let (generation, role, process, lifecycle_epoch) = boot_identity();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let object = handoff
            .mint(generation, role, process, lifecycle_epoch, REGISTRY)
            .unwrap();
        let buffer = ObjectRef::new(HandleType::Buffer, 1, 1).unwrap();
        let mut external = ExternalObjects { retain_calls: 0 };
        {
            let mut router =
                BootObjectRouter::new(&mut external, &mut handoff, &mut machine_facets);
            assert_eq!(router.retain(object), Err(KernelStatus::OperationDenied));
            assert_eq!(router.retain(buffer), Ok(()));
        }
        assert_eq!(external.retain_calls, 1);
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Minted);
    }
}
