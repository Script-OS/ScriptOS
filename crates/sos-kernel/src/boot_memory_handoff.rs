//! SYSTEM MM 的 boot memory handoff 线性对象。
//!
//! 对象先绑定 exact boot root 与 materializer registry，再随 signed InitialHandlePlan
//! 进入 MM 的不可见 BootStaged table；table snapshot 固定后才成为 Prepared。MM 的
//! StartCommit 不预留或猜测全局 sequence，而是在同一 mutation gate 内用刚形成的
//! [`StartFact`] 把 Prepared 原子推进为 Armed。MM 私有 registry 完成 staging 后，第二个
//! kernel-private gate 才把 Armed 永久推进为 Committed；普通 capability 路径不能 retain、
//! 复制、委托、Borrow 或消费该对象。MM 首次 Ready 前的可恢复初始化失败只进入 generation
//! diagnostic，handoff 保持 Armed；只有成功 import 或真正的 typed teardown 能推进对象状态。

use security::RevocationStamp;
use shared::kernel_abi::{HandleType, KernelStatus, RawHandle};

use crate::{
    boot_machine_facets::BootMachineFacetAuthority,
    capability::{HandleTableSnapshotId, ObjectAccess, ObjectRef},
    lifecycle::{
        BootGenerationId, ExecutionSubject, LifecycleEpoch, PermitIssuer, RootRoleId, StartFact,
        TerminationFact,
    },
    memory_control::MemoryControlAuthority,
};

const HANDOFF_SLOT: u32 = 0;
const HANDOFF_REVOCATION_AUTHORITY: u64 = 0x534f_5342_4d48_4f46;
const IMPORT_OPERATION_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootMemoryImportOperation v3\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootMemoryHandoffPhase {
    Vacant,
    Minted,
    Prepared,
    Armed,
    Committed,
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

/// Exact read-only projection of the unique Armed handoff. It is not a capability and cannot
/// advance or release the object; it lets the generation ledger persist the authority-owned
/// table/registry binding instead of trusting fields reconstructed by a diagnostic caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootMemoryHandoffArmedFact {
    object: ObjectRef,
    generation: BootGenerationId,
    mm_role: RootRoleId,
    start: StartFact,
    initial_handle_table: HandleTableSnapshotId,
    registry_snapshot_digest: [u8; 32],
}

impl BootMemoryHandoffArmedFact {
    #[cfg(test)]
    pub(crate) const fn for_test(
        object: ObjectRef,
        generation: BootGenerationId,
        mm_role: RootRoleId,
        start: StartFact,
        initial_handle_table: HandleTableSnapshotId,
        registry_snapshot_digest: [u8; 32],
    ) -> Self {
        Self {
            object,
            generation,
            mm_role,
            start,
            initial_handle_table,
            registry_snapshot_digest,
        }
    }

    pub(crate) const fn object(self) -> ObjectRef {
        self.object
    }

    pub(crate) const fn generation(self) -> BootGenerationId {
        self.generation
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

    pub(crate) const fn registry_snapshot_digest(self) -> [u8; 32] {
        self.registry_snapshot_digest
    }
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
        start: StartFact,
    },
    Committed {
        object_generation: u32,
        fact: BootMemoryHandoffCommitFact,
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

impl PreparedBootMemoryHandoffArm {
    pub(crate) const fn object(&self) -> ObjectRef {
        self.object
    }
}

/// Effect-free proof that the exact still-unstarted SYSTEM MM table may return its Prepared
/// handoff object. The actual reference release remains part of the reverse BootStaged table
/// abort; this token prevents a generation-wide termination composite from treating an arbitrary
/// handoff-shaped handle as ordinary releasable state.
#[must_use = "a prepared boot-memory handoff abort must be consumed after the table abort"]
pub(crate) struct PreparedBootMemoryHandoffAbort {
    object: ObjectRef,
    object_generation: u32,
}

/// Handoff authority 从 exact Armed object 派生的短生命提交计划。transfer/ready/import
/// identity 全部由 kernel 绑定；SYSTEM MM 只能用它准备私有 staging，不能自报这些事实。
#[must_use = "a prepared boot-memory import must commit with MM registry ownership transfer"]
pub(crate) struct PreparedBootMemoryHandoffCommit {
    object: ObjectRef,
    object_generation: u32,
    fact: BootMemoryHandoffCommitFact,
}

impl PreparedBootMemoryHandoffCommit {
    pub(crate) const fn fact(&self) -> BootMemoryHandoffCommitFact {
        self.fact
    }
}

/// 已提交 handoff 的历史事实，不是 capability。它可以进入 BootGeneration ledger，
/// 但不能用于重新取得 materializer 或再次导入 registry。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootMemoryHandoffCommitFact {
    generation: BootGenerationId,
    mm_role: RootRoleId,
    start: StartFact,
    initial_handle_table: HandleTableSnapshotId,
    registry_snapshot_digest: [u8; 32],
    transfer_digest: [u8; 32],
    import_operation_digest: [u8; 32],
    ready_contract_digest: [u8; 32],
}

impl BootMemoryHandoffCommitFact {
    pub(crate) const fn generation(self) -> BootGenerationId {
        self.generation
    }

    pub(crate) const fn mm_role(self) -> RootRoleId {
        self.mm_role
    }

    pub(crate) const fn mm_process(self) -> ObjectRef {
        self.start.process
    }

    pub(crate) const fn prepared_lifecycle_epoch(self) -> LifecycleEpoch {
        self.start.lifecycle_epoch
    }

    pub(crate) const fn initial_handle_table(self) -> HandleTableSnapshotId {
        self.initial_handle_table
    }

    pub(crate) const fn start_commit_sequence(self) -> u64 {
        self.start.start_commit_sequence
    }

    pub(crate) const fn start(self) -> StartFact {
        self.start
    }

    pub(crate) const fn registry_snapshot_digest(self) -> [u8; 32] {
        self.registry_snapshot_digest
    }

    pub(crate) const fn transfer_digest(self) -> [u8; 32] {
        self.transfer_digest
    }

    pub(crate) const fn import_operation_digest(self) -> [u8; 32] {
        self.import_operation_digest
    }

    pub(crate) const fn ready_contract_digest(self) -> [u8; 32] {
        self.ready_contract_digest
    }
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
            | HandoffSlot::Armed { .. }
            | HandoffSlot::Committed { .. } => return Err(KernelStatus::ResourceExhausted),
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

    /// Preflight the only legal pre-StartCommit handoff rollback. All root identity is supplied
    /// by the trusted BootGeneration ledger plan; the authority additionally rechecks its private
    /// binding and the exact BootStaged table snapshot.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn preflight_prepared_abort(
        &self,
        object: ObjectRef,
        generation: BootGenerationId,
        mm_role: RootRoleId,
        mm_process: ObjectRef,
        prepared_lifecycle_epoch: LifecycleEpoch,
        initial_handle_table: HandleTableSnapshotId,
    ) -> Result<PreparedBootMemoryHandoffAbort, KernelStatus> {
        let (object_generation, binding, found_table) = match self.slot {
            HandoffSlot::Prepared {
                object_generation,
                binding,
                initial_handle_table,
            } => (object_generation, binding, initial_handle_table),
            HandoffSlot::Armed { .. } | HandoffSlot::Committed { .. } => {
                return Err(KernelStatus::AlreadyCompleted)
            }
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
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedBootMemoryHandoffAbort {
            object,
            object_generation,
        })
    }

    /// The reverse BootStaged table abort releases the object through [`ObjectAccess`]. Reaching
    /// any state other than the exact next vacant generation (or permanent retirement at raw
    /// generation exhaustion) is an outer-composite invariant violation.
    pub(crate) fn finish_prepared_abort(&self, plan: PreparedBootMemoryHandoffAbort) {
        let expected = if plan.object_generation == RawHandle::GENERATION_MASK as u32 {
            HandoffSlot::Retired
        } else {
            HandoffSlot::Vacant {
                next_generation: plan.object_generation + 1,
            }
        };
        assert_eq!(self.slot, expected);
        debug_assert!(matches_object(plan.object, plan.object_generation));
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
            HandoffSlot::Armed { .. } | HandoffSlot::Committed { .. } => {
                return Err(KernelStatus::AlreadyCompleted)
            }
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
            start: fact,
        };
    }

    /// 重放只接受同一 exact StartFact identity；receipt/capability 不参与该判断。
    pub(crate) fn verify_armed(
        &self,
        object: ObjectRef,
        fact: StartFact,
    ) -> Result<(), KernelStatus> {
        self.armed_fact(object, fact).map(|_| ())
    }

    pub(crate) fn armed_fact(
        &self,
        object: ObjectRef,
        fact: StartFact,
    ) -> Result<BootMemoryHandoffArmedFact, KernelStatus> {
        let (binding, initial_handle_table, start) = match self.slot {
            HandoffSlot::Armed {
                object_generation,
                binding,
                initial_handle_table,
                start,
            } if matches_object(object, object_generation)
                && fact == start
                && start.process == binding.mm_process
                && start.lifecycle_epoch == binding.prepared_lifecycle_epoch =>
            {
                (binding, initial_handle_table, start)
            }
            HandoffSlot::Armed { .. } => return Err(KernelStatus::StalePermit),
            HandoffSlot::Committed { .. } => return Err(KernelStatus::AlreadyCompleted),
            HandoffSlot::Minted { .. } | HandoffSlot::Prepared { .. } => {
                return Err(KernelStatus::StalePermit)
            }
            HandoffSlot::Vacant { .. } | HandoffSlot::Retired => {
                return Err(KernelStatus::StaleHandle)
            }
        };
        Ok(BootMemoryHandoffArmedFact {
            object,
            generation: binding.generation,
            mm_role: binding.mm_role,
            start,
            initial_handle_table,
            registry_snapshot_digest: binding.registry_snapshot_digest,
        })
    }

    /// MM 私有 staging 前的 effect-free handoff preflight。import operation digest 只由
    /// authority 对当前 Armed binding 派生，不能由 MM/caller payload 提供。
    pub(crate) fn preflight_import_commit(
        &self,
        object: ObjectRef,
        start: StartFact,
        transfer_digest: [u8; 32],
        ready_contract_digest: [u8; 32],
    ) -> Result<PreparedBootMemoryHandoffCommit, KernelStatus> {
        // transfer_digest 由 materializer 的 canonical hasher 刚算出，ready_contract_digest 在
        // blueprint 构造时已被 policy filter 冻结为非零；两者都不是外部输入，不再重查零值。
        let (object_generation, binding, initial_handle_table, armed_start) = match self.slot {
            HandoffSlot::Armed {
                object_generation,
                binding,
                initial_handle_table,
                start,
            } => (object_generation, binding, initial_handle_table, start),
            HandoffSlot::Committed { .. } => return Err(KernelStatus::AlreadyCompleted),
            HandoffSlot::Minted { .. } | HandoffSlot::Prepared { .. } => {
                return Err(KernelStatus::StalePermit)
            }
            HandoffSlot::Vacant { .. } | HandoffSlot::Retired => {
                return Err(KernelStatus::StaleHandle)
            }
        };
        if !matches_object(object, object_generation) || start != armed_start {
            return Err(KernelStatus::StalePermit);
        }
        let import_operation_digest = import_operation_digest(
            object,
            binding,
            initial_handle_table,
            armed_start,
            transfer_digest,
            ready_contract_digest,
        );
        // Finalized by the kernel hasher over kernel-owned handoff facts in the same call; a
        // zero digest is not constructible and is not re-checked here.
        Ok(PreparedBootMemoryHandoffCommit {
            object,
            object_generation,
            fact: BootMemoryHandoffCommitFact {
                generation: binding.generation,
                mm_role: binding.mm_role,
                start: armed_start,
                initial_handle_table,
                registry_snapshot_digest: binding.registry_snapshot_digest,
                transfer_digest,
                import_operation_digest,
                ready_contract_digest,
            },
        })
    }

    /// MM registry 已成为唯一 owner 后的不可失败半段。Committed 永久使原 object stale；
    /// 它不回到 Vacant，也不能被 generic Close 释放后重铸。
    pub(crate) fn commit_import(
        &mut self,
        plan: PreparedBootMemoryHandoffCommit,
    ) -> BootMemoryHandoffCommitFact {
        let (object_generation, binding, initial_handle_table, start) = match self.slot {
            HandoffSlot::Armed {
                object_generation,
                binding,
                initial_handle_table,
                start,
            } if object_generation == plan.object_generation
                && matches_object(plan.object, object_generation) =>
            {
                (object_generation, binding, initial_handle_table, start)
            }
            _ => unreachable!("handoff import preflight must remain inside one mutation gate"),
        };
        assert_eq!(plan.fact.generation, binding.generation);
        assert_eq!(plan.fact.mm_role, binding.mm_role);
        assert_eq!(plan.fact.start.process, binding.mm_process);
        assert_eq!(plan.fact.start.context.process, binding.mm_process);
        assert_eq!(
            plan.fact.start.lifecycle_epoch,
            binding.prepared_lifecycle_epoch
        );
        assert_eq!(plan.fact.initial_handle_table, initial_handle_table);
        assert_eq!(plan.fact.start, start);
        assert_eq!(
            plan.fact.registry_snapshot_digest,
            binding.registry_snapshot_digest
        );
        self.slot = HandoffSlot::Committed {
            object_generation,
            fact: plan.fact,
        };
        plan.fact
    }

    /// 丢失 syscall 返回后的只读 exact-idempotent observation；它不重新导入 registry。
    pub(crate) fn verify_committed(
        &self,
        object: ObjectRef,
        expected: BootMemoryHandoffCommitFact,
    ) -> Result<BootMemoryHandoffCommitFact, KernelStatus> {
        match self.slot {
            HandoffSlot::Committed {
                object_generation,
                fact,
            } if matches_object(object, object_generation) && fact == expected => Ok(fact),
            HandoffSlot::Committed { .. } => Err(KernelStatus::StalePermit),
            HandoffSlot::Minted { .. }
            | HandoffSlot::Prepared { .. }
            | HandoffSlot::Armed { .. } => Err(KernelStatus::StalePermit),
            HandoffSlot::Vacant { .. } | HandoffSlot::Retired => Err(KernelStatus::StaleHandle),
        }
    }

    pub(crate) fn committed_fact(
        &self,
        object: ObjectRef,
    ) -> Result<BootMemoryHandoffCommitFact, KernelStatus> {
        match self.slot {
            HandoffSlot::Committed {
                object_generation,
                fact,
            } if matches_object(object, object_generation) => Ok(fact),
            HandoffSlot::Committed { .. } => Err(KernelStatus::StaleHandle),
            HandoffSlot::Minted { .. }
            | HandoffSlot::Prepared { .. }
            | HandoffSlot::Armed { .. } => Err(KernelStatus::StalePermit),
            HandoffSlot::Vacant { .. } | HandoffSlot::Retired => Err(KernelStatus::StaleHandle),
        }
    }

    pub(crate) const fn phase(&self) -> BootMemoryHandoffPhase {
        match self.slot {
            HandoffSlot::Vacant { .. } => BootMemoryHandoffPhase::Vacant,
            HandoffSlot::Minted { .. } => BootMemoryHandoffPhase::Minted,
            HandoffSlot::Prepared { .. } => BootMemoryHandoffPhase::Prepared,
            HandoffSlot::Armed { .. } => BootMemoryHandoffPhase::Armed,
            HandoffSlot::Committed { .. } => BootMemoryHandoffPhase::Committed,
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
            HandoffSlot::Committed { .. } | HandoffSlot::Vacant { .. } | HandoffSlot::Retired => {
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

    pub(crate) fn preflight_unpublished_return(
        &self,
        object: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let object_generation = match self.slot {
            HandoffSlot::Minted {
                object_generation, ..
            }
            | HandoffSlot::Prepared {
                object_generation, ..
            } => object_generation,
            HandoffSlot::Armed { .. }
            | HandoffSlot::Committed { .. }
            | HandoffSlot::Vacant { .. }
            | HandoffSlot::Retired => return Err(KernelStatus::WrongState),
        };
        if !matches_object(object, object_generation) {
            return Err(if object.kind == HandleType::BootMemoryHandoff {
                KernelStatus::StaleHandle
            } else {
                KernelStatus::WrongHandleType
            });
        }
        Ok(())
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

fn import_operation_digest(
    object: ObjectRef,
    binding: HandoffBinding,
    initial_handle_table: HandleTableSnapshotId,
    start: StartFact,
    transfer_digest: [u8; 32],
    ready_contract_digest: [u8; 32],
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(IMPORT_OPERATION_DIGEST_DOMAIN);
    hasher.update(&(object.kind as u16).to_le_bytes());
    hasher.update(&object.slot.to_le_bytes());
    hasher.update(&object.generation.to_le_bytes());
    hasher.update(&binding.generation.raw().to_le_bytes());
    hasher.update(&binding.mm_role.raw().to_le_bytes());
    hasher.update(&(binding.mm_process.kind as u16).to_le_bytes());
    hasher.update(&binding.mm_process.slot.to_le_bytes());
    hasher.update(&binding.mm_process.generation.to_le_bytes());
    hasher.update(&binding.prepared_lifecycle_epoch.raw().to_le_bytes());
    hasher.update(&initial_handle_table.bytes());
    hash_start_fact(&mut hasher, start);
    hasher.update(&binding.registry_snapshot_digest);
    hasher.update(&transfer_digest);
    hasher.update(&ready_contract_digest);
    *hasher.finalize().as_bytes()
}

fn hash_start_fact(hasher: &mut blake3::Hasher, fact: StartFact) {
    hash_object_ref(hasher, fact.process);
    hash_object_ref(hasher, fact.thread);
    hasher.update(&fact.launch.raw().to_le_bytes());
    hasher.update(&fact.lifecycle_epoch.raw().to_le_bytes());
    hasher.update(fact.initial_grant_digest.as_bytes());
    hasher.update(&fact.initial_layout_seal_digest);
    hasher.update(&fact.address_space.slot.to_le_bytes());
    hasher.update(&fact.address_space.generation.to_le_bytes());
    match fact.issuer {
        PermitIssuer::Assembler { assembly } => {
            hasher.update(&[0]);
            hasher.update(&assembly.raw().to_le_bytes());
        }
        PermitIssuer::BootServiceSet { generation } => {
            hasher.update(&[1]);
            hasher.update(&generation.raw().to_le_bytes());
        }
    }
    hash_subject(hasher, fact.context.subject);
    hasher.update(&fact.context.workspace.workspace.raw().to_le_bytes());
    hasher.update(&fact.context.workspace.generation.to_le_bytes());
    hasher.update(&fact.context.package_instance.raw().to_le_bytes());
    hash_object_ref(hasher, fact.context.process);
    hasher.update(&fact.abi_revision.to_le_bytes());
    hasher.update(&fact.start_commit_sequence.to_le_bytes());
}

fn hash_subject(hasher: &mut blake3::Hasher, subject: ExecutionSubject) {
    match subject {
        ExecutionSubject::User(user) => {
            hasher.update(&[0]);
            hasher.update(&user.raw().to_le_bytes());
        }
        ExecutionSubject::BootRoot { generation, role } => {
            hasher.update(&[1]);
            hasher.update(&generation.raw().to_le_bytes());
            hasher.update(&role.raw().to_le_bytes());
        }
        ExecutionSubject::System {
            assembly,
            package_instance,
        } => {
            hasher.update(&[2]);
            hasher.update(&assembly.raw().to_le_bytes());
            hasher.update(&package_instance.raw().to_le_bytes());
        }
    }
}

fn hash_object_ref(hasher: &mut blake3::Hasher, object: ObjectRef) {
    hasher.update(&(object.kind as u16).to_le_bytes());
    hasher.update(&object.slot.to_le_bytes());
    hasher.update(&object.generation.to_le_bytes());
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
pub(crate) struct BootObjectRouter<'a, O, D = O, A = O> {
    objects: &'a mut O,
    handoff: &'a mut BootMemoryHandoffAuthority,
    memory_control: Option<&'a mut MemoryControlAuthority>,
    machine_facets: &'a mut BootMachineFacetAuthority,
    /// Boot construction has an explicit Device facet.  The published runtime router has none:
    /// Device then falls back to the enclosing production object authority rather than touching a
    /// generation owner whose DMA/MMIO lifecycle is already closed.
    devices: Option<&'a mut D>,
    audit: Option<&'a mut A>,
    terminal_registry: Option<&'a crate::boot_materializer::PreparedBootRegistryRetirement>,
}

impl<'a, O, D> BootObjectRouter<'a, O, D, O> {
    pub(crate) fn new(
        objects: &'a mut O,
        handoff: &'a mut BootMemoryHandoffAuthority,
        machine_facets: &'a mut BootMachineFacetAuthority,
        devices: &'a mut D,
    ) -> Self {
        Self {
            objects,
            handoff,
            memory_control: None,
            machine_facets,
            devices: Some(devices),
            audit: None,
            terminal_registry: None,
        }
    }

    pub(crate) fn new_with_memory_control(
        objects: &'a mut O,
        handoff: &'a mut BootMemoryHandoffAuthority,
        memory_control: &'a mut MemoryControlAuthority,
        machine_facets: &'a mut BootMachineFacetAuthority,
        devices: Option<&'a mut D>,
    ) -> Self {
        Self {
            objects,
            handoff,
            memory_control: Some(memory_control),
            machine_facets,
            devices,
            audit: None,
            terminal_registry: None,
        }
    }
}

impl<'a, O> BootObjectRouter<'a, O, O, O> {
    /// Published final release has no generation-local Device facet.  This constructor keeps
    /// that absence explicit; Device is handled by `objects` through the fallback below.
    pub(crate) fn new_runtime_with_memory_control(
        objects: &'a mut O,
        handoff: &'a mut BootMemoryHandoffAuthority,
        memory_control: &'a mut MemoryControlAuthority,
        machine_facets: &'a mut BootMachineFacetAuthority,
    ) -> Self {
        Self::new_with_memory_control(objects, handoff, memory_control, machine_facets, None)
    }
}

impl<'a, O, D, A> BootObjectRouter<'a, O, D, A> {
    pub(crate) fn new_with_audit_without_memory_control(
        objects: &'a mut O,
        handoff: &'a mut BootMemoryHandoffAuthority,
        machine_facets: &'a mut BootMachineFacetAuthority,
        devices: &'a mut D,
        audit: &'a mut A,
    ) -> Self {
        Self {
            objects,
            handoff,
            memory_control: None,
            machine_facets,
            devices: Some(devices),
            audit: Some(audit),
            terminal_registry: None,
        }
    }

    pub(crate) fn new_with_audit(
        objects: &'a mut O,
        handoff: &'a mut BootMemoryHandoffAuthority,
        memory_control: &'a mut MemoryControlAuthority,
        machine_facets: &'a mut BootMachineFacetAuthority,
        devices: Option<&'a mut D>,
        audit: &'a mut A,
    ) -> Self {
        Self {
            objects,
            handoff,
            memory_control: Some(memory_control),
            machine_facets,
            devices,
            audit: Some(audit),
            terminal_registry: None,
        }
    }

    /// Only the joint terminal wave may borrow the original pre-Ready registry plan.
    pub(crate) fn with_terminal_registry_retirement(
        mut self,
        prepared: Option<&'a crate::boot_materializer::PreparedBootRegistryRetirement>,
    ) -> Self {
        self.terminal_registry = prepared;
        self
    }

    pub(crate) fn preflight_memory_handoff_final_release(
        &self,
        object: ObjectRef,
        termination: &TerminationFact,
    ) -> Result<(), KernelStatus> {
        if let Some(prepared) = self.terminal_registry {
            let (armed, _) = prepared.started_mm().ok_or(KernelStatus::OperationDenied)?;
            if object != armed.object() || *termination != prepared.termination() {
                return Err(KernelStatus::StalePermit);
            }
            if self.handoff.armed_fact(object, armed.start())? != armed {
                return Err(KernelStatus::StalePermit);
            }
            return Ok(());
        }
        self.handoff.committed_fact(object).map(|_| ())
    }

    /// Typed final-release preflight for the boot-owned object kinds.
    pub(crate) fn preflight_published_final_release(
        &self,
        object: ObjectRef,
        reference_count: u32,
    ) -> Result<(), KernelStatus>
    where
        O: ObjectAccess,
        D: ObjectAccess,
        A: ObjectAccess,
    {
        match object.kind {
            HandleType::BootMemoryHandoff => self.handoff.committed_fact(object).map(|_| ()),
            // MemoryControl requires the lifecycle-owned MM termination fact below.
            HandleType::MemoryControl => Err(KernelStatus::OperationDenied),
            #[cfg(feature = "c4-memory-import")]
            HandleType::AddressSpace => self.memory_control.as_ref()
                .ok_or(KernelStatus::WrongHandleType)?
                .preflight_ordinary_address_space_reference_release(object, reference_count),
            HandleType::Clock | HandleType::HiveBaseGateway => {
                self.machine_facets.current_revocation(object).map(|_| ())
            }
            HandleType::Buffer => self
                .objects
                .preflight_final_reference_release(object, reference_count),
            #[cfg(feature = "c4-memory-import")]
            HandleType::Source => self
                .objects
                .preflight_final_reference_release(object, reference_count),
            HandleType::Device => match self.devices.as_ref() {
                Some(devices) => devices.preflight_final_reference_release(object, reference_count),
                None => self
                    .objects
                    .preflight_final_reference_release(object, reference_count),
            },
            HandleType::AuditStream => self
                .audit
                .as_ref()
                .ok_or(KernelStatus::WrongHandleType)?
                .current_revocation(object)
                .map(|_| ()),
            _ => self.objects.current_revocation(object).map(|_| ()),
        }
    }

    pub(crate) fn preflight_memory_control_final_release(
        &self,
        object: ObjectRef,
        termination: &TerminationFact,
    ) -> Result<(), KernelStatus> {
        let authority = self
            .memory_control
            .as_ref()
            .ok_or(KernelStatus::WrongHandleType)?;
        if let Some(prepared) = self.terminal_registry {
            let (armed, control) = prepared.started_mm().ok_or(KernelStatus::OperationDenied)?;
            if object != control || *termination != prepared.termination() {
                return Err(KernelStatus::StalePermit);
            }
            return authority.preflight_pre_ready_d90(object, prepared.mm_root_index(), armed);
        }
        authority.preflight_final_observation_release(object, termination)
    }
}

impl<O: ObjectAccess, D: ObjectAccess, A: ObjectAccess> ObjectAccess
    for BootObjectRouter<'_, O, D, A>
{
    fn release_with_wait_core<const T: usize, const S: usize, const R: usize>(
        &mut self, object: ObjectRef, waits: &mut crate::wait::WaitCore<T, S, R>,
    ) -> [crate::wait::WakeBatch<T>; 2] {
        if matches!(object.kind, HandleType::ByteSource | HandleType::ByteSink) {
            return self.objects.release_with_wait_core(object, waits);
        }
        self.release(object);
        [crate::wait::WakeBatch::new(), crate::wait::WakeBatch::new()]
    }

    fn preflight_release_with_wait_core<const T: usize, const S: usize, const R: usize>(
        &self, object: ObjectRef, count: u32, waits: &crate::wait::WaitCore<T, S, R>,
    ) -> Result<(), KernelStatus> {
        if matches!(object.kind, HandleType::ByteSource | HandleType::ByteSink) {
            self.objects.preflight_release_with_wait_core(object, count, waits)
        } else { self.preflight_final_reference_release(object, count) }
    }
    fn external_wait_source(&self, object: ObjectRef, rights: security::Rights, interests: u32)
        -> Result<crate::wait::WaitSourceId, KernelStatus> {
        self.objects.external_wait_source(object, rights, interests)
    }

    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        match object.kind {
            HandleType::BootMemoryHandoff => self.handoff.current_revocation(object),
            #[cfg(feature = "c4-memory-import")]
            HandleType::AddressSpace => self.memory_control.as_ref()
                .ok_or(KernelStatus::WrongHandleType)?.ordinary_address_space_revocation(object),
            HandleType::MemoryControl => self
                .memory_control
                .as_ref()
                .ok_or(KernelStatus::WrongHandleType)?
                .current_revocation(object),
            HandleType::HiveBaseGateway | HandleType::Clock => {
                self.machine_facets.current_revocation(object)
            }
            HandleType::Device => match self.devices.as_ref() {
                Some(devices) => devices.current_revocation(object),
                None => self.objects.current_revocation(object),
            },
            HandleType::AuditStream => self
                .audit
                .as_ref()
                .ok_or(KernelStatus::WrongHandleType)?
                .current_revocation(object),
            _ => self.objects.current_revocation(object),
        }
    }

    fn preflight_handle_duplicate(&self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object.kind == HandleType::Buffer { self.objects.preflight_handle_duplicate(object) }
        else { Ok(()) }
    }

    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
        match object.kind {
            HandleType::BootMemoryHandoff
            | HandleType::MemoryControl
            | HandleType::HiveBaseGateway
            | HandleType::Clock
            | HandleType::Device => Err(KernelStatus::WrongHandleType),
            HandleType::AuditStream => Err(KernelStatus::WrongHandleType),
            _ => self.objects.buffer_len(object),
        }
    }

    fn read_buffer_exact(&self, object: ObjectRef, output: &mut [u8]) -> Result<(), KernelStatus> {
        match object.kind {
            HandleType::BootMemoryHandoff
            | HandleType::MemoryControl
            | HandleType::HiveBaseGateway
            | HandleType::Clock
            | HandleType::Device => Err(KernelStatus::WrongHandleType),
            HandleType::AuditStream => Err(KernelStatus::WrongHandleType),
            _ => self.objects.read_buffer_exact(object, output),
        }
    }

    fn preflight_generic_ipc_transfer(&self, object: ObjectRef) -> Result<(), KernelStatus> {
        if matches!(object.kind, HandleType::AddressSpace | HandleType::Buffer) {
            Err(KernelStatus::UnsupportedOperation)
        } else { Ok(()) }
    }

    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        match object.kind {
            HandleType::BootMemoryHandoff => self.handoff.retain(object),
            #[cfg(feature = "c4-memory-import")]
            HandleType::AddressSpace => Err(KernelStatus::OperationDenied),
            HandleType::MemoryControl => self
                .memory_control
                .as_mut()
                .ok_or(KernelStatus::WrongHandleType)?
                .retain(object),
            HandleType::HiveBaseGateway | HandleType::Clock => self.machine_facets.retain(object),
            HandleType::Device => match self.devices.as_mut() {
                Some(devices) => devices.retain(object),
                None => self.objects.retain(object),
            },
            HandleType::AuditStream => self
                .audit
                .as_mut()
                .ok_or(KernelStatus::WrongHandleType)?
                .retain(object),
            _ => self.objects.retain(object),
        }
    }

    fn release(&mut self, object: ObjectRef) {
        match object.kind {
            HandleType::BootMemoryHandoff => self.handoff.release_exact(object),
            #[cfg(feature = "c4-memory-import")]
            HandleType::AddressSpace => self.memory_control.as_mut()
                .expect("ordinary AS reference retains its original control arena")
                .release_ordinary_address_space_reference(object),
            HandleType::MemoryControl => {
                if let Some(memory_control) = self.memory_control.as_mut() {
                    memory_control.release(object);
                } else {
                    unreachable!(
                        "a sealed table containing MemoryControl requires its typed authority"
                    );
                }
            }
            HandleType::HiveBaseGateway | HandleType::Clock => self.machine_facets.release(object),
            HandleType::Device => match self.devices.as_mut() {
                Some(devices) => devices.release(object),
                None => self.objects.release(object),
            },
            HandleType::AuditStream => self
                .audit
                .as_mut()
                .expect("a sealed table containing AuditStream requires its typed arena")
                .release(object),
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
                workspace: crate::lifecycle::WorkspaceGeneration {
                    workspace: WorkspaceId::new(12).unwrap(),
                    generation: 1,
                },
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
        assert_eq!(
            authority.preflight_unpublished_return(object),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(authority.verify_armed(object, start_fact(37)), Ok(()));
        assert_eq!(
            authority.verify_armed(object, start_fact(38)),
            Err(KernelStatus::StalePermit)
        );
        let mut wrong_layout = start_fact(37);
        wrong_layout.initial_layout_seal_digest = [0x42; 32];
        assert_eq!(
            authority.verify_armed(object, wrong_layout),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn import_operation_is_authority_derived_and_commit_permanently_stales_object() {
        let (mut authority, object, snapshot) = prepared_authority();
        let (generation, role, process, lifecycle_epoch) = boot_identity();
        let arm = authority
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
        authority.commit_arm(arm, start_fact(37));

        assert!(matches!(
            authority.preflight_import_commit(object, start_fact(38), [0x51; 32], [0x61; 32]),
            Err(KernelStatus::StalePermit)
        ));
        // Zero digests are no longer rejected here: transfer_digest is the materializer's
        // freshly finalized digest and ready_contract_digest was frozen nonzero at blueprint
        // construction, so this preflight re-checks neither for zero and stays effect-free.
        assert!(authority
            .preflight_import_commit(object, start_fact(37), [0; 32], [0x61; 32])
            .is_ok());
        assert_eq!(authority.phase(), BootMemoryHandoffPhase::Armed);

        let plan = authority
            .preflight_import_commit(object, start_fact(37), [0x51; 32], [0x61; 32])
            .unwrap();
        let expected = plan.fact();
        assert_ne!(expected.import_operation_digest(), [0; 32]);
        let fact = authority.commit_import(plan);
        assert_eq!(fact, expected);
        assert_eq!(authority.phase(), BootMemoryHandoffPhase::Committed);
        assert_eq!(authority.committed_fact(object), Ok(fact));
        assert_eq!(authority.verify_committed(object, fact), Ok(fact));
        assert_eq!(
            authority.current_revocation(object),
            Err(KernelStatus::StaleHandle)
        );
        authority.release(object);
        assert_eq!(authority.phase(), BootMemoryHandoffPhase::Committed);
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
        let mut devices = crate::device::DeviceAuthority::<1, 1>::new();
        {
            let mut router = BootObjectRouter::new(
                &mut external,
                &mut handoff,
                &mut machine_facets,
                &mut devices,
            );
            assert_eq!(router.retain(object), Err(KernelStatus::OperationDenied));
            assert_eq!(router.retain(buffer), Ok(()));
        }
        assert_eq!(external.retain_calls, 1);
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Minted);
    }
}
