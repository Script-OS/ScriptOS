//! Buffer 半区的 composite object authority。
//!
//! 按 docs/architecture/kernel/ipc.md §2.16 AUTH-1：`IpcObjectRouter` 只路由 Endpoint/Invocation/Reply；Buffer 和
//! 尚未实现的 File/device 必须落在 IPC 模块之外。本类型拥有不可变控制
//! [`BufferArena`]，对其它 kind 返回 `WrongHandleType`。它仍是 host-testable
//! mechanism：不铸造生产 StartCommit handle，也不是 MM-backed 数据面。

use crate::buffer::BufferArena;
use crate::capability::{ObjectAccess, ObjectRef};
use crate::wait::{WaitObjectAccess, WaitSourceId};
use security::{RevocationStamp, Rights};
use shared::kernel_abi::{HandleType, KernelStatus};

pub struct ObjectAuthority<const BUFFERS: usize, const BYTES: usize> {
    buffers: BufferArena<BUFFERS, BYTES>,
}

impl<const BUFFERS: usize, const BYTES: usize> ObjectAuthority<BUFFERS, BYTES> {
    pub const fn new() -> Self {
        Self {
            buffers: BufferArena::new(),
        }
    }

    /// 铸造控制 Buffer 的初始 owned reference。发布进 HandleTable 是转移，不再 retain。
    pub fn mint_buffer(
        &mut self,
        bytes: &[u8],
        revocation: RevocationStamp,
    ) -> Result<ObjectRef, KernelStatus> {
        self.buffers.create(bytes, revocation)
    }

    pub fn buffer_references(&self, object: ObjectRef) -> Result<u32, KernelStatus> {
        self.buffers.reference_count(object)
    }
}

impl<const BUFFERS: usize, const BYTES: usize> Default for ObjectAuthority<BUFFERS, BYTES> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const BUFFERS: usize, const BYTES: usize> ObjectAccess for ObjectAuthority<BUFFERS, BYTES> {
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        if object.kind != HandleType::Buffer {
            return Err(KernelStatus::WrongHandleType);
        }
        self.buffers.current_revocation(object)
    }

    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
        if object.kind != HandleType::Buffer {
            return Err(KernelStatus::WrongHandleType);
        }
        self.buffers.buffer_len(object)
    }

    fn read_buffer_exact(&self, object: ObjectRef, output: &mut [u8]) -> Result<(), KernelStatus> {
        if object.kind != HandleType::Buffer {
            return Err(KernelStatus::WrongHandleType);
        }
        self.buffers.read_buffer_exact(object, output)
    }

    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object.kind != HandleType::Buffer {
            return Err(KernelStatus::WrongHandleType);
        }
        self.buffers.retain(object)
    }

    fn release(&mut self, object: ObjectRef) {
        if object.kind == HandleType::Buffer {
            self.buffers.release(object);
        }
    }
}

/// S1 生产接线（docs/roadmap/milestones/closed-world-cutover.md §15.1）：本 authority 只拥有不可变控制 Buffer，而控制
/// Buffer 不是 WaitSource（AUTH-1 纪律）。S2 第一个 waitable typed arena
/// （Endpoint/Invocation composite）接入 production 时在此按 exact
/// interface 解释 Wait right 与 interest mask；此前一律结构化拒绝，不伪造
/// source，也不把普通 Buffer 冒充 waitable 对象。
impl<const BUFFERS: usize, const BYTES: usize> WaitObjectAccess
    for ObjectAuthority<BUFFERS, BYTES>
{
    fn resolve_wait_source(
        &self,
        object: ObjectRef,
        granted_rights: Rights,
        interests: u32,
    ) -> Result<WaitSourceId, KernelStatus> {
        let _ = (object, granted_rights, interests);
        Err(KernelStatus::UnsupportedOperation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{HandleTable, BUFFER_READ};
    use crate::lifecycle::{
        AddressSpaceId, AssemblyRevision, ExecutionContext, ExitOperationId, GrantSnapshotId,
        LaunchOperationId, LifecycleEpoch, PackageInstanceId, PermitIssuer, ProcessLifecycle,
        ReclaimDomain, StartCommitAuthority, TerminationActor, TerminationCause, UserId,
        WorkspaceId,
    };
    use security::{Deadline, GrantBounds, GrantCeiling};
    use shared::kernel_abi::KERNEL_ABI_REVISION;

    type Life = StartCommitAuthority<1, 1, 1, 4>;
    type Objects = ObjectAuthority<2, 64>;

    fn grant() -> GrantCeiling {
        GrantCeiling::new(
            GrantBounds::new(BUFFER_READ, Deadline::new(100, 3), 8, 0),
            RevocationStamp::new(11, 9),
        )
    }

    fn start_live(life: &mut Life) -> crate::capability::ObjectRef {
        let process = life
            .allocate_draft(LifecycleEpoch::new(1).unwrap())
            .unwrap();
        life.prepare(
            process,
            ExecutionContext {
                user: UserId::new(10).unwrap(),
                workspace: WorkspaceId::new(20).unwrap(),
                package_instance: PackageInstanceId::new(30).unwrap(),
            },
            GrantSnapshotId::new(40).unwrap(),
            AddressSpaceId::new(1, process.generation).unwrap(),
            KERNEL_ABI_REVISION,
        )
        .unwrap();
        let permit = life
            .seal_permit(
                PermitIssuer::Assembler {
                    assembly: AssemblyRevision::new(60).unwrap(),
                },
                LaunchOperationId::new(30).unwrap(),
                process,
            )
            .unwrap();
        let mut source: HandleTable<1> = HandleTable::new();
        life.start_commit(&mut source, permit, &Objects::new(), Deadline::new(50, 3))
            .unwrap();
        process
    }

    #[test]
    fn file_and_endpoint_kinds_are_not_owned_here() {
        let objects = Objects::new();
        let file = ObjectRef::new(HandleType::File, 0, 1).unwrap();
        let endpoint = ObjectRef::new(HandleType::Endpoint, 0, 1).unwrap();
        assert_eq!(
            objects.current_revocation(file),
            Err(KernelStatus::WrongHandleType)
        );
        assert_eq!(
            objects.buffer_len(endpoint),
            Err(KernelStatus::WrongHandleType)
        );
    }

    /// S1：control Buffer 不是 WaitSource--resolve_wait_source 必须结构化
    /// 拒绝（S2 waitable arena 接入前的 production 语义），不伪造 source。
    #[test]
    fn control_buffer_is_not_a_wait_source() {
        use crate::wait::WaitObjectAccess;

        let mut objects = ObjectAuthority::<1, 64>::new();
        let buffer = objects
            .mint_buffer(b"ctrl", RevocationStamp::new(11, 9))
            .unwrap();
        // 即使 grant 满权、interest 全置，解析仍先于解释被拒绝。
        assert_eq!(
            objects.resolve_wait_source(buffer, Rights::ALL, u32::MAX),
            Err(KernelStatus::UnsupportedOperation)
        );
    }

    #[test]
    fn minted_buffer_survives_live_install_and_is_released_on_finalize() {
        let mut life = Life::new();
        let mut objects = Objects::new();
        let process = start_live(&mut life);
        let buffer = objects
            .mint_buffer(b"grant-window", RevocationStamp::new(11, 9))
            .unwrap();
        assert_eq!(objects.buffer_references(buffer), Ok(1));
        life.install_live(process, buffer, grant()).unwrap();
        assert_eq!(objects.buffer_references(buffer), Ok(1));

        let exit = ExitOperationId::new(80).unwrap();
        let fact = life
            .declare_exit(
                process,
                exit,
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0,
            )
            .unwrap();
        assert_eq!(fact.attachment_count, 1);
        assert_eq!(fact.attachments[0], Some(buffer));

        life.begin_reclaim(process, exit).unwrap();
        life.record_reclaim_receipt(process, exit, ReclaimDomain::HandleTable)
            .unwrap();
        life.record_reclaim_receipt(process, exit, ReclaimDomain::AddressSpace)
            .unwrap();
        assert_eq!(
            life.finalize(process, exit, &mut objects),
            Ok(crate::lifecycle::FinalizedFact {
                process,
                exit,
                threads_released: 1,
                handles_closed: 1,
            })
        );
        assert_eq!(
            life.process_lifecycle(process),
            Ok(ProcessLifecycle::Completed)
        );
        assert_eq!(
            objects.buffer_references(buffer),
            Err(KernelStatus::StaleHandle)
        );
    }
}
