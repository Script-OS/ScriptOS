//! Read original checked provenance through the provider's existing live Reply.
use super::*;

impl<PUB> ProductionRuntimeAuthority<PUB>
where PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS> {
    /// Shared same-gate condition for owner-issued File/EnvView references. The Reply selects
    /// an actual pending call; the LA selector can only address the actual origin process table.
    #[cfg(any(test,target_arch="riscv64"))]
    pub(super) unsafe fn live_reply_user_scope(target:*mut Self,provider:ObjectRef,reply:RawHandle,
        selector:RawHandle,now:Deadline)->Result<shared::caller_user_scope::UserScope,KernelStatus>{
        let life=&*core::ptr::addr_of!((*target).lifecycle);
        let cap=life.process_handle_table(provider)?.resolve(reply,HandleType::Reply,REPLY_USE)?;
        let replies=&*core::ptr::addr_of!((*target).replies);
        cap.grant.permits(REPLY_USE,now,0,replies.current_revocation(cap.object)?).map_err(map_grant_use_error)?;
        let (invocation,binding)=replies.binding_for_use(cap.object,provider)?;
        let authority=InvocationAuthority::new(&mut *core::ptr::addr_of_mut!((*target).invocations),&mut *core::ptr::addr_of_mut!((*target).waits));
        if !authority.is_pending(invocation)?{return Err(KernelStatus::AlreadyCompleted);}
        let context=authority.call_context(invocation)?;
        if authority.reply_binding(invocation)?!=binding||binding.call!=context.call||binding.deadline!=context.deadline||context.origin!=context.current_sender{return Err(KernelStatus::OperationDenied);}
        let caller=context.origin.local().ok_or(KernelStatus::OperationDenied)?;
        if binding.caller!=Some(caller.process)||life.sealed_caller(caller.process)?!=caller||caller.workspace!=life.start_fact(provider)?.context.workspace{return Err(KernelStatus::StalePermit);}
        match caller.subject {
            ExecutionSubject::User(user) if selector==RawHandle::INVALID=>{
                // Original IPC derives this sole pending observation from the actual caller's
                // Endpoint grant, independently of the shorter RPC execution deadline.
                let (_,observation)=life.process_handle_table(caller.process)?
                    .unique_occupied_handle_for_object(invocation)?.ok_or(KernelStatus::OperationDenied)?;
                observation.grant.permits(Rights::NONE,now,0,authority.current_revocation(invocation)?)
                    .map_err(map_grant_use_error)?;
                let end=observation.grant.bounds.deadline;
                if end.clock_epoch!=now.clock_epoch||end.ticks<=now.ticks{return Err(KernelStatus::DeadlineExceeded);}
                Ok(shared::caller_user_scope::UserScope{
                    user:user.raw(),workspace:caller.workspace.workspace.raw(),generation:caller.workspace.generation,
                    clock_epoch:end.clock_epoch,expires:end.ticks})
            },
            ExecutionSubject::BootRoot{..} if selector!=RawHandle::INVALID=>life.observe_caller_user_launch_scope(caller.process,selector,now),
            _=>Err(KernelStatus::OperationDenied),
        }
    }
    #[cfg(target_arch="riscv64")]
    pub(crate) unsafe fn dispatch_formal_reply_user_scope(target:*mut Self,execution:&FormalFirstVuExecution,
        request:CapInvokeRequest)->Result<TrapResultWords,KernelStatus>{
        shared::caller_user_scope::validate_request(request)?;
        let now=Self::formal_boot_now(target)?;
        if request.deadline.clock_epoch!=now.clock_epoch{return Err(KernelStatus::ClockEpochMismatch);}
        if request.deadline.ticks<=now.ticks{return Err(KernelStatus::DeadlineExceeded);}
        let life=&*core::ptr::addr_of!((*target).lifecycle);
        let start=life.start_fact(execution.process())?;
        match start.context.subject {
            ExecutionSubject::System{..}=>{if Self::validate_formal_current_content_execution(target,execution)?!=start{return Err(KernelStatus::StalePermit);}},
            ExecutionSubject::BootRoot{..}=>{validate_formal_current_active_provider_service_trap(target,execution)?;},
            _=>return Err(KernelStatus::OperationDenied),
        }
        let scope=Self::live_reply_user_scope(target,start.process,request.target,RawHandle::from_raw_unchecked(request.inline_words[0]),now)?;
        let life=&*core::ptr::addr_of!((*target).lifecycle);
        let mut bytes=[0;shared::caller_user_scope::BYTES];
        for (out,word) in bytes.chunks_exact_mut(8).zip(scope.words()){out.copy_from_slice(&word.to_le_bytes());}
        let write=life.prepare_current_user_range(request.inline_words[1],bytes.len(),crate::lifecycle::CurrentUserAccess::Write)?;
        crate::uaccess::copy_to_current_user(write,&bytes)?;
        Ok(TrapResultWords{words:[0,bytes.len() as u64,0,0]})
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_reply_caller_source(
        target: *mut Self, execution: &FormalFirstVuExecution, request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        shared::caller_source::validate_request(request)?;
        let now = Self::formal_boot_now(target)?;
        let end = Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
        if end.clock_epoch != now.clock_epoch { return Err(KernelStatus::ClockEpochMismatch); }
        if end.ticks <= now.ticks { return Err(KernelStatus::DeadlineExceeded); }
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        let start = life.start_fact(execution.process())?;
        match start.context.subject {
            ExecutionSubject::System { .. } => {
                if Self::validate_formal_current_content_execution(target, execution)? != start {
                    return Err(KernelStatus::StalePermit);
                }
            }
            ExecutionSubject::BootRoot { .. } => {
                validate_formal_current_active_provider_service_trap(target, execution)?;
            }
            _ => return Err(KernelStatus::OperationDenied),
        }
        let cap = life.process_handle_table(start.process)?.resolve(request.target,
            HandleType::Reply, REPLY_USE)?;
        let replies = &*core::ptr::addr_of!((*target).replies);
        cap.grant.permits(REPLY_USE, now, 0, replies.current_revocation(cap.object)?)
            .map_err(map_grant_use_error)?;
        let (invocation, binding) = replies.binding_for_use(cap.object, start.process)?;
        let authority = InvocationAuthority::new(
            &mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).waits));
        if !authority.is_pending(invocation)? { return Err(KernelStatus::AlreadyCompleted); }
        let context = authority.call_context(invocation)?;
        if authority.reply_binding(invocation)? != binding || binding.call != context.call
            || binding.deadline != context.deadline {
            return Err(KernelStatus::StalePermit);
        }
        let source = match context.current_sender {
            crate::invocation::InvocationCallerIdentity::Local(caller) => {
        let caller = caller;
        if binding.caller != Some(caller.process) || life.sealed_caller(caller.process)? != caller {
            return Err(KernelStatus::StalePermit);
        }
        let caller_start = life.start_fact(caller.process)?;
        let (birth, _) = life.ordinary_live_namespace_birth(caller.process, caller_start.lifecycle_epoch)?
            .ok_or(KernelStatus::OperationDenied)?;
        let (source, instance) = birth.checked_target.ok_or(KernelStatus::OperationDenied)?;
        shared::caller_source::CallerSource::new(source, instance)
            .ok_or(KernelStatus::StalePermit)?
            }
            crate::invocation::InvocationCallerIdentity::Peer(identity)
                if context.origin == context.current_sender && context.delegation.depth == 0
                    && binding.caller.is_none()
                    && identity.subject_kind == shared::kernel_abi::ReceivedSubjectKind::System
                    && identity.issuer_kind == shared::kernel_abi::ReceivedIssuerKind::Assembler =>
                context.peer_source.ok_or(KernelStatus::OperationDenied)?,
            _ => return Err(KernelStatus::OperationDenied),
        };
        let observation = source.encode();
        life.validate_current_formal_execution(execution)?;
        let write = life.prepare_current_user_range(request.inline_words[0], observation.len(),
            crate::lifecycle::CurrentUserAccess::Write)?;
        crate::uaccess::copy_to_current_user(write, &observation)?;
        Ok(TrapResultWords { words: [0, observation.len() as u64, 0, 0] })
    }
}
