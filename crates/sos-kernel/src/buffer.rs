//! 内核持有的不可变控制 Buffer 对象。
//!
//! 这是 [`ObjectRef`] 后面的第一个真实 typed object arena。每个槽拥有一个 exact
//! 授权字节窗口、object generation、revocation stamp 和 kernel reference count。
//! 字节在发布后不可变，因此 descriptor consumer 可以先校验长度再复制有界前缀，
//! 不与写者竞争。大块共享内存/DMA Buffer 后续仍复用 Buffer handle 契约，但必须由
//! MM backing 和显式 transfer state 支撑；不能把本控制面 snapshot 弱化成隐式共享写。

use crate::capability::{ObjectAccess, ObjectRef};
use security::RevocationStamp;
use shared::kernel_abi::{HandleType, KernelStatus};

#[derive(Clone, Copy)]
enum BufferSlot<const BYTES: usize> {
    Vacant {
        next_generation: u32,
    },
    Live {
        generation: u32,
        bytes: [u8; BYTES],
        len: usize,
        references: u32,
        revocation: RevocationStamp,
        terminal_revoked: bool,
    },
    Retired,
}

impl<const BYTES: usize> BufferSlot<BYTES> {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

/// 不可变 Buffer 窗口的固定容量 arena。
///
/// `N` 与 `BYTES` 是 kernel resource-policy 参数，不是 Native ABI 字段。创建 Buffer
/// 同时建立第一个 owned reference；把该 reference 发布进 HandleTable 是转移而非再加
/// 一次引用。Duplicate/Borrow/Delegate 走 [`ObjectAccess`] retain hook，Close 与
/// lifecycle teardown 走不可失败的 release hook。
pub struct BufferArena<const N: usize, const BYTES: usize> {
    slots: [BufferSlot<BYTES>; N],
}

impl<const N: usize, const BYTES: usize> BufferArena<N, BYTES> {
    pub const fn new() -> Self {
        assert!(N <= u32::MAX as usize);
        Self {
            slots: [BufferSlot::fresh(); N],
        }
    }

    /// 创建一个不可变授权窗口及其初始 owned reference。
    pub fn create(
        &mut self,
        bytes: &[u8],
        revocation: RevocationStamp,
    ) -> Result<ObjectRef, KernelStatus> {
        if bytes.len() > BYTES {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let slot = self
            .slots
            .iter()
            .position(|slot| matches!(slot, BufferSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.slots[slot] {
            BufferSlot::Vacant { next_generation } => next_generation,
            BufferSlot::Live { .. } | BufferSlot::Retired => unreachable!(),
        };
        let mut owned = [0u8; BYTES];
        owned[..bytes.len()].copy_from_slice(bytes);
        self.slots[slot] = BufferSlot::Live {
            generation,
            bytes: owned,
            len: bytes.len(),
            references: 1,
            revocation,
            terminal_revoked: false,
        };
        Ok(ObjectRef::new(HandleType::Buffer, slot as u32, generation)
            .expect("live Buffer generation must be non-zero"))
    }

    /// 推进 exact object 的 revocation epoch，禁止回绕。
    pub fn revoke(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        let slot = self.locate(object)?;
        let (revocation, terminal_revoked) = match &mut self.slots[slot] {
            BufferSlot::Live {
                revocation,
                terminal_revoked,
                ..
            } => (revocation, terminal_revoked),
            BufferSlot::Vacant { .. } | BufferSlot::Retired => unreachable!(),
        };
        if *terminal_revoked {
            return Ok(());
        }
        if revocation.epoch == u64::MAX {
            // 没有下一 epoch 可以区分旧 grant；进入只可 release 的 fail-closed
            // 终态，不能让 max-epoch grant 永久保持可用。
            *terminal_revoked = true;
            return Ok(());
        }
        revocation.epoch += 1;
        Ok(())
    }

    pub fn reference_count(&self, object: ObjectRef) -> Result<u32, KernelStatus> {
        let slot = self.locate(object)?;
        match self.slots[slot] {
            BufferSlot::Live { references, .. } => Ok(references),
            BufferSlot::Vacant { .. } | BufferSlot::Retired => unreachable!(),
        }
    }

    fn locate(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
        if object.kind != HandleType::Buffer {
            return Err(KernelStatus::WrongHandleType);
        }
        let slot = object.slot as usize;
        if slot >= N {
            return Err(KernelStatus::InvalidHandle);
        }
        match self.slots[slot] {
            BufferSlot::Live { generation, .. } if generation == object.generation => Ok(slot),
            BufferSlot::Vacant { next_generation: 1 } => Err(KernelStatus::InvalidHandle),
            BufferSlot::Live { .. } | BufferSlot::Vacant { .. } => Err(KernelStatus::StaleHandle),
            BufferSlot::Retired => Err(KernelStatus::StaleHandle),
        }
    }

    fn release_reference(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        let slot = self.locate(object)?;
        let (generation, destroy) = match &mut self.slots[slot] {
            BufferSlot::Live {
                generation,
                bytes,
                references,
                ..
            } => {
                assert!(*references != 0, "live Buffer cannot have zero references");
                *references -= 1;
                if *references == 0 {
                    bytes.fill(0);
                }
                (*generation, *references == 0)
            }
            BufferSlot::Vacant { .. } | BufferSlot::Retired => unreachable!(),
        };
        if destroy {
            self.slots[slot] = if generation == u32::MAX {
                BufferSlot::Retired
            } else {
                BufferSlot::Vacant {
                    next_generation: generation + 1,
                }
            };
        }
        Ok(())
    }
}

impl<const N: usize, const BYTES: usize> ObjectAccess for BufferArena<N, BYTES> {
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        let slot = self.locate(object)?;
        match self.slots[slot] {
            BufferSlot::Live {
                revocation,
                terminal_revoked: false,
                ..
            } => Ok(revocation),
            BufferSlot::Live {
                terminal_revoked: true,
                ..
            } => Err(KernelStatus::OperationDenied),
            BufferSlot::Vacant { .. } | BufferSlot::Retired => unreachable!(),
        }
    }

    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
        let slot = self.locate(object)?;
        match self.slots[slot] {
            BufferSlot::Live {
                len,
                terminal_revoked: false,
                ..
            } => Ok(len),
            BufferSlot::Live {
                terminal_revoked: true,
                ..
            } => Err(KernelStatus::OperationDenied),
            BufferSlot::Vacant { .. } | BufferSlot::Retired => unreachable!(),
        }
    }

    fn read_buffer_exact(&self, object: ObjectRef, output: &mut [u8]) -> Result<(), KernelStatus> {
        let slot = self.locate(object)?;
        match &self.slots[slot] {
            BufferSlot::Live {
                bytes,
                len,
                terminal_revoked: false,
                ..
            } => {
                if output.len() > *len {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                output.copy_from_slice(&bytes[..output.len()]);
                Ok(())
            }
            BufferSlot::Live {
                terminal_revoked: true,
                ..
            } => Err(KernelStatus::OperationDenied),
            BufferSlot::Vacant { .. } | BufferSlot::Retired => unreachable!(),
        }
    }

    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        let slot = self.locate(object)?;
        match &mut self.slots[slot] {
            BufferSlot::Live {
                references,
                terminal_revoked: false,
                ..
            } => {
                *references = references
                    .checked_add(1)
                    .ok_or(KernelStatus::ResourceExhausted)?;
                Ok(())
            }
            BufferSlot::Live {
                terminal_revoked: true,
                ..
            } => Err(KernelStatus::OperationDenied),
            BufferSlot::Vacant { .. } | BufferSlot::Retired => unreachable!(),
        }
    }

    fn release(&mut self, object: ObjectRef) {
        self.release_reference(object)
            .expect("ObjectAccess::release requires one exact live kernel reference");
    }
}

impl<const N: usize, const BYTES: usize> Default for BufferArena<N, BYTES> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{dispatch_cap_invoke, HandleTable, BUFFER_READ};
    use security::{Deadline, GrantBounds, GrantCeiling, Rights};
    use shared::kernel_abi::{
        AbsoluteDeadline, CapInvokeControl, CapInvokeRequest, GrantRestriction, InvokeMode,
        OperationId, RawHandle, META_OPERATION_CLOSE, META_OPERATION_DUPLICATE,
        META_OPERATION_RESTRICT,
    };

    type Arena = BufferArena<2, 64>;
    const READ: Rights = Rights::from_bits(1);
    const WRITE: Rights = Rights::from_bits(2);

    fn grant(rights: Rights, stamp: RevocationStamp) -> GrantCeiling {
        GrantCeiling::new(
            GrantBounds::new(rights, Deadline::new(100, 7), 64, 1),
            stamp,
        )
    }

    fn request(
        operation: OperationId,
        target: RawHandle,
        descriptor: RawHandle,
    ) -> CapInvokeRequest {
        CapInvokeRequest {
            target,
            control: CapInvokeControl::new(operation, InvokeMode::Blocking, 0, 0).unwrap(),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0; 2],
            descriptor,
        }
    }

    #[test]
    fn immutable_window_reads_bounded_prefix_and_rejects_overrun() {
        let stamp = RevocationStamp::new(4, 9);
        let mut arena = Arena::new();
        let object = arena.create(&[1, 2, 3, 4], stamp).unwrap();
        assert_eq!(arena.buffer_len(object), Ok(4));
        let mut prefix = [0; 2];
        arena.read_buffer_exact(object, &mut prefix).unwrap();
        assert_eq!(prefix, [1, 2]);
        assert_eq!(
            arena.read_buffer_exact(object, &mut [0; 5]),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn last_release_advances_object_generation_and_blocks_stale_reference() {
        let stamp = RevocationStamp::new(4, 9);
        let mut arena: BufferArena<1, 8> = BufferArena::new();
        let old = arena.create(&[0xaa], stamp).unwrap();
        arena.retain(old).unwrap();
        assert_eq!(arena.reference_count(old), Ok(2));
        arena.release(old);
        assert_eq!(arena.reference_count(old), Ok(1));
        arena.release(old);
        assert_eq!(arena.buffer_len(old), Err(KernelStatus::StaleHandle));

        let fresh = arena.create(&[0xbb], stamp).unwrap();
        assert_eq!(fresh.slot, old.slot);
        assert_eq!(fresh.generation, old.generation + 1);
        assert_eq!(arena.buffer_len(old), Err(KernelStatus::StaleHandle));
    }

    #[test]
    fn revocation_changes_epoch_without_wrapping_or_destroying_object() {
        let mut arena = Arena::new();
        let object = arena
            .create(&[1], RevocationStamp::new(8, u64::MAX - 1))
            .unwrap();
        assert_eq!(arena.revoke(object), Ok(()));
        assert_eq!(
            arena.current_revocation(object),
            Ok(RevocationStamp::new(8, u64::MAX))
        );
        assert_eq!(arena.revoke(object), Ok(()));
        assert_eq!(
            arena.current_revocation(object),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(arena.retain(object), Err(KernelStatus::OperationDenied));
        assert_eq!(arena.revoke(object), Ok(()));
        assert_eq!(arena.reference_count(object), Ok(1));
    }

    #[test]
    fn generation_exhaustion_retires_buffer_slot() {
        let mut arena: BufferArena<1, 8> = BufferArena::new();
        arena.slots[0] = BufferSlot::Vacant {
            next_generation: u32::MAX,
        };
        let last = arena.create(&[1], RevocationStamp::new(8, 1)).unwrap();
        arena.release(last);
        assert_eq!(
            arena.create(&[2], RevocationStamp::new(8, 1)),
            Err(KernelStatus::ResourceExhausted)
        );
    }

    #[test]
    fn real_buffer_arena_drives_formal_meta_dispatch_and_reference_hooks() {
        let stamp = RevocationStamp::new(14, 3);
        let restriction = GrantRestriction {
            rights: READ.bits(),
            deadline_ticks: 90,
            operation_budget_ceiling: 32,
            deadline_epoch: 7,
            delegation_depth: 0,
            reserved: [0; 3],
        };
        let mut arena = Arena::new();
        let target_object = arena.create(&[0x55], stamp).unwrap();
        let descriptor_object = arena.create(&restriction.to_le_bytes(), stamp).unwrap();
        let mut table: HandleTable<4> = HandleTable::new();
        let target = table
            .issue(
                target_object,
                grant(Rights::from_bits(READ.bits() | WRITE.bits()), stamp),
            )
            .unwrap();
        let descriptor = table
            .issue(descriptor_object, grant(BUFFER_READ, stamp))
            .unwrap();

        let restricted = dispatch_cap_invoke(
            &mut table,
            &mut arena,
            request(META_OPERATION_RESTRICT, target, descriptor),
            Deadline::new(10, 7),
        );
        assert_eq!(restricted.words, [KernelStatus::Success as u64, 0, 0, 0]);
        assert_eq!(
            table.resolve(target, HandleType::Buffer, WRITE),
            Err(KernelStatus::OperationDenied)
        );

        let duplicated = dispatch_cap_invoke(
            &mut table,
            &mut arena,
            request(META_OPERATION_DUPLICATE, target, descriptor),
            Deadline::new(10, 7),
        );
        assert_eq!(duplicated.words[0], KernelStatus::Success as u64);
        let duplicate = RawHandle::from_raw_unchecked(duplicated.words[1]);
        assert_eq!(arena.reference_count(target_object), Ok(2));

        for handle in [duplicate, target, descriptor] {
            let closed = dispatch_cap_invoke(
                &mut table,
                &mut arena,
                request(META_OPERATION_CLOSE, handle, RawHandle::INVALID),
                Deadline::new(999, 99),
            );
            assert_eq!(closed.words, [KernelStatus::Success as u64, 0, 0, 0]);
        }
        assert_eq!(
            arena.reference_count(target_object),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            arena.reference_count(descriptor_object),
            Err(KernelStatus::StaleHandle)
        );
    }
}
