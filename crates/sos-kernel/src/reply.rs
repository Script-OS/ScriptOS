//! 一次性 ReplyHandle 对象。
//!
//! Reply object 自身只保存不可变的 Invocation reply binding 和引用生命周期；真正的
//! Invocation terminal commit 由 `ipc_core::IpcAuthority` 在同时持有 Reply、Invocation
//! 与 WaitCore gate 时完成。ReplyHandle 数值或 provider payload 不能选择 caller、
//! endpoint 或 CallId。

use core::mem::MaybeUninit;

use crate::capability::ObjectRef;
use crate::invocation::InvocationReplyBinding;
use security::{RevocationStamp, Rights};
use shared::kernel_abi::{HandleType, KernelStatus};

pub const REPLY_USE: Rights = Rights::from_bits(1 << 0);
pub const REPLY_DELEGATE: Rights = Rights::from_bits(1 << 1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReplyState {
    Available,
    Consumed,
}

#[derive(Clone, Copy)]
struct LiveReply {
    generation: u32,
    invocation: ObjectRef,
    binding: InvocationReplyBinding,
    revocation: RevocationStamp,
    references: u32,
    holds_invocation: bool,
    state: ReplyState,
}

#[derive(Clone, Copy)]
enum ReplySlot {
    Vacant { next_generation: u32 },
    Live(LiveReply),
    Retired,
}

impl ReplySlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

pub struct ReplyArena<const N: usize> {
    slots: [ReplySlot; N],
}

impl<const N: usize> ReplyArena<N> {
    pub const fn new() -> Self {
        Self {
            slots: [ReplySlot::fresh(); N],
        }
    }

    pub(crate) fn init_in_place(out: &mut MaybeUninit<Self>) {
        let this = out.as_mut_ptr();
        // SAFETY: every slot is initialized exactly once before publication.
        unsafe {
            let slots = core::ptr::addr_of_mut!((*this).slots).cast::<ReplySlot>();
            for index in 0..N {
                slots.add(index).write(ReplySlot::fresh());
            }
        }
    }

    pub fn has_capacity(&self) -> bool {
        self.slots
            .iter()
            .any(|slot| matches!(slot, ReplySlot::Vacant { .. }))
    }

    /// 调用者必须已经为 Reply object retain exact Invocation 一次。新对象的唯一
    /// reference 将直接转归 provider HandleTable 中即将发布的 ReplyHandle。
    pub fn create(
        &mut self,
        invocation: ObjectRef,
        binding: InvocationReplyBinding,
        revocation: RevocationStamp,
    ) -> Result<ObjectRef, KernelStatus> {
        validate_ref(invocation, HandleType::Invocation)?;
        if let Some(caller) = binding.caller {
            validate_ref(caller, HandleType::Process)?;
        }
        validate_ref(binding.authority.provider, HandleType::Process)?;
        validate_ref(binding.authority.endpoint, HandleType::Endpoint)?;
        if binding.call.generation == 0 || binding.authority.endpoint_epoch == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let slot = self
            .slots
            .iter()
            .position(|slot| matches!(slot, ReplySlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.slots[slot] {
            ReplySlot::Vacant { next_generation } => next_generation,
            ReplySlot::Live(_) | ReplySlot::Retired => unreachable!(),
        };
        self.slots[slot] = ReplySlot::Live(LiveReply {
            generation,
            invocation,
            binding,
            revocation,
            references: 1,
            holds_invocation: true,
            state: ReplyState::Available,
        });
        ObjectRef::new(HandleType::Reply, slot as u32, generation)
            .ok_or(KernelStatus::ResourceExhausted)
    }

    pub fn binding_for_use(
        &self,
        reply: ObjectRef,
        provider: ObjectRef,
    ) -> Result<(ObjectRef, InvocationReplyBinding), KernelStatus> {
        let live = self.locate(reply)?;
        if live.binding.authority.provider != provider {
            return Err(KernelStatus::OperationDenied);
        }
        if live.state != ReplyState::Available {
            return Err(KernelStatus::AlreadyCompleted);
        }
        Ok((live.invocation, live.binding))
    }

    /// Resolve the live parent Invocation used as delegation proof. This does
    /// not consume the one-shot reply authority; the caller's HandleTable must
    /// independently prove REPLY_DELEGATE before entering this arena.
    pub fn binding_for_delegation(
        &self,
        reply: ObjectRef,
        provider: ObjectRef,
    ) -> Result<(ObjectRef, InvocationReplyBinding), KernelStatus> {
        let (invocation, binding) = self.binding_for_use(reply, provider)?;
        if binding.caller.is_none() {
            return Err(KernelStatus::OperationDenied);
        }
        Ok((invocation, binding))
    }

    /// exact authorized reply attempt 已经令 Invocation terminal 或观察到它先终结后，
    /// 消费 object-level one-shot。返回此前由 Reply object 持有的 Invocation reference。
    pub fn commit_consumed(&mut self, reply: ObjectRef) -> Result<ObjectRef, KernelStatus> {
        let live = *self.locate(reply)?;
        if live.state != ReplyState::Available || !live.holds_invocation {
            return Err(KernelStatus::AlreadyCompleted);
        }
        let mut consumed = live;
        consumed.state = ReplyState::Consumed;
        consumed.holds_invocation = false;
        self.slots[reply.slot as usize] = ReplySlot::Live(consumed);
        Ok(live.invocation)
    }

    pub fn current_revocation(&self, reply: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        Ok(self.locate(reply)?.revocation)
    }

    pub fn retain(&mut self, reply: ObjectRef) -> Result<(), KernelStatus> {
        let live = *self.locate(reply)?;
        let mut retained = live;
        retained.references = retained
            .references
            .checked_add(1)
            .ok_or(KernelStatus::ResourceExhausted)?;
        self.slots[reply.slot as usize] = ReplySlot::Live(retained);
        Ok(())
    }

    /// 返回最后一个 ReplyHandle 关闭时需要同步释放的 Invocation reference。
    pub fn release(&mut self, reply: ObjectRef) -> Result<Option<ObjectRef>, KernelStatus> {
        let live = *self.locate(reply)?;
        let mut released = live;
        released.references = released
            .references
            .checked_sub(1)
            .expect("live Reply object reference cannot underflow");
        let slot = reply.slot as usize;
        if released.references != 0 {
            self.slots[slot] = ReplySlot::Live(released);
            return Ok(None);
        }
        let held = if released.holds_invocation {
            Some(released.invocation)
        } else {
            None
        };
        self.slots[slot] = vacated_after(released.generation);
        Ok(held)
    }

    fn locate(&self, reply: ObjectRef) -> Result<&LiveReply, KernelStatus> {
        validate_ref(reply, HandleType::Reply)?;
        let slot = reply.slot as usize;
        match self.slots.get(slot) {
            Some(ReplySlot::Live(live)) if live.generation == reply.generation => Ok(live),
            Some(ReplySlot::Live(_))
            | Some(ReplySlot::Vacant { .. })
            | Some(ReplySlot::Retired) => Err(KernelStatus::StaleHandle),
            None => Err(KernelStatus::InvalidHandle),
        }
    }
}

impl<const N: usize> Default for ReplyArena<N> {
    fn default() -> Self {
        Self::new()
    }
}

const fn vacated_after(generation: u32) -> ReplySlot {
    if generation == u32::MAX {
        ReplySlot::Retired
    } else {
        ReplySlot::Vacant {
            next_generation: generation + 1,
        }
    }
}

fn validate_ref(object: ObjectRef, expected: HandleType) -> Result<(), KernelStatus> {
    if object.generation == 0 {
        return Err(KernelStatus::InvalidHandle);
    }
    if object.kind != expected {
        return Err(KernelStatus::WrongHandleType);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invocation::{CallId, ReplyAuthority};
    use security::Deadline;

    #[test]
    fn peer_caller_reply_is_provider_owned_but_cannot_delegate() {
        let object = |kind, slot| ObjectRef::new(kind, slot, 1).unwrap();
        let invocation = object(HandleType::Invocation, 1);
        let provider = object(HandleType::Process, 2);
        let binding = InvocationReplyBinding {
            call: CallId { slot: 1, generation: 1 },
            caller: None,
            authority: ReplyAuthority {
                provider,
                endpoint: object(HandleType::Endpoint, 3),
                endpoint_epoch: 4,
            },
            deadline: Deadline::new(10, 1),
        };
        let mut arena = ReplyArena::<1>::new();
        let reply = arena.create(invocation, binding, RevocationStamp::new(1, 1)).unwrap();
        assert_eq!(arena.binding_for_use(reply, provider), Ok((invocation, binding)));
        assert_eq!(arena.binding_for_delegation(reply, provider), Err(KernelStatus::OperationDenied));
        assert_eq!(arena.commit_consumed(reply), Ok(invocation));
    }
}
