//! Actual Native Environment consumer. Values become launch input only beside the real EnvView.
use crate::boot_invocation as io;
use alloc::vec::Vec;
use runtime_native::trap::{
    self, InvocationStartResult, KernelCallError, KernelCallSuccess, TrapCall,
};
use shared::{environment_service as env, kernel_abi::*};
#[derive(Debug)]
pub struct LaunchEnvironment {
    pub reference: RawHandle,
    pub view: env::View,
    pub bytes: Vec<u8>,
}
impl LaunchEnvironment {
    pub fn check(&self) -> Result<(), KernelCallError> {
        env::check_block(self.view, &self.bytes)
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
        Ok(())
    }
}
fn call(
    process: RawHandle,
    clock: RawHandle,
    endpoint: RawHandle,
    r: env::Request,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<InvocationResultEnvelope, KernelCallError> {
    let mut b = [0; InvocationDescriptorHeader::BYTE_LEN + 72 + 2 * HandleAttachment::BYTE_LEN];
    let n = r
        .descriptor(end, &mut b)
        .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    let d = execute(
        TrapCall::snapshot_control_buffer(process, b.as_ptr() as u64, n as u64, end)
            .map_err(KernelCallError::Kernel)?,
    )
    .and_then(|r| trap::ControlBufferSnapshot::from_call_success(r, n as u64))?;
    let started = execute(
        TrapCall::endpoint_invoke_start(
            endpoint,
            r.operation,
            0,
            [0; 2],
            d.handle(),
            if r.view.is_some() { 2 } else { 1 },
            end,
        )
        .map_err(KernelCallError::Kernel)?,
    )
    .and_then(InvocationStartResult::from_call_success);
    let closed =
        execute(TrapCall::close_control_buffer(d.handle()).map_err(KernelCallError::Kernel)?)
            .and_then(KernelCallSuccess::expect_empty);
    closed?;
    let invocation = started?.invocation();
    let result = io::take_terminal(invocation, end, clock, env::CALL_TICKS, execute);
    execute(TrapCall::close_invocation(invocation).map_err(KernelCallError::Kernel)?)
        .and_then(KernelCallSuccess::expect_empty)?;
    let e = result?;
    if e.transport_status != KernelStatus::Success {
        return Err(KernelCallError::Kernel(e.transport_status));
    }
    if e.delivery_status != KernelStatus::Success {
        return Err(KernelCallError::Kernel(e.delivery_status));
    }
    if e.provider_status != 0 {
        return Err(KernelCallError::Kernel(match e.provider_status {
            2 => KernelStatus::OperationDenied,
            3 => KernelStatus::StalePermit,
            4 => KernelStatus::ResourceExhausted,
            _ => KernelStatus::WrongState,
        }));
    }
    Ok(e)
}
/// Open the real single activation and obtain this exact immutable snapshot. Caller retains its
/// actual reference until the original MM launch terminal, including cancellation/unknown paths.
/// The provider transfers the exact immutable block through the original ControlBuffer owner.
/// # Safety
/// Handles and the caller-local User LA are the actual retained launch inputs. Unknown custody
/// follows this Assembler generation's D90; no second capture is issued after an unknown result.
#[cfg(target_os = "scriptos")]
pub unsafe fn prepare(
    process: RawHandle,
    clock: RawHandle,
    endpoint: RawHandle,
    caller_local_la: RawHandle,
    policy: shared::environment_policy::EnvironmentPolicy<'_>,
    end: AbsoluteDeadline,
) -> Result<LaunchEnvironment, KernelCallError> {
    unsafe {
        prepare_with(
            process,
            clock,
            endpoint,
            caller_local_la,
            policy,
            end,
            &mut |c| runtime_native::trap::invoke(c),
        )
    }
}
unsafe fn prepare_with(
    process: RawHandle,
    clock: RawHandle,
    endpoint: RawHandle,
    caller_local_la: RawHandle,
    policy: shared::environment_policy::EnvironmentPolicy<'_>,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<LaunchEnvironment, KernelCallError> {
    let shared::environment_policy::EnvironmentPolicy::CallerView{visible_keys,maximum_block_bytes}=policy
        else{return Err(KernelCallError::NonCanonicalSuccess)};
    let keys=env::Map::key_selection(visible_keys).map_err(|_|KernelCallError::NonCanonicalSuccess)?;
    let selection=execute(TrapCall::snapshot_control_buffer(process,keys.bytes().as_ptr()as u64,
        keys.bytes().len()as u64,end).map_err(KernelCallError::Kernel)?)
        .and_then(|r|trap::ControlBufferSnapshot::from_call_success(r,keys.bytes().len()as u64))?;
    let r=env::Request{operation:env::CAPTURE_VIEW,action:0,offset:0,bytes:keys.bytes().len()as u64,
        expected:maximum_block_bytes as u64,caller_local_la,id:[0;32],buffer:selection.handle(),view:None};
    let captured=call(process,clock,endpoint,r,end,execute)?;
    execute(TrapCall::close_control_buffer(selection.handle()).map_err(KernelCallError::Kernel)?)
        .and_then(KernelCallSuccess::expect_empty)?;
    if captured.result_attachment_count!=2 || captured.delivered_attachment_count!=2
        ||captured.attachments[0].decode().is_none_or(|p|p.kind!=HandleType::ServiceReference)
        ||captured.attachments[1].decode().is_none_or(|p|p.kind!=HandleType::Buffer){
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    let reference=captured.attachments[0];let block=captured.attachments[1];
    let result=(||{
        let mut facts=[0;10];
        let (key,expires)=execute(TrapCall::service_reference_resolve_environment(reference,facts.as_mut_ptr()as u64,end)
            .map_err(KernelCallError::Kernel)?).and_then(trap::environment_view_from_call_success)?;
        let view=env::View::from_words(facts,expires).ok_or(KernelCallError::NonCanonicalSuccess)?;
        if key!=view.revision || captured.inline_words!=[view.revision,view.bytes as u64]{return Err(KernelCallError::NonCanonicalSuccess);}
        let mut bytes=Vec::new();bytes.try_reserve_exact(view.bytes).map_err(|_|KernelCallError::Kernel(KernelStatus::ResourceExhausted))?;
        bytes.resize(view.bytes,0);
        let mut offset=0;
        while offset<view.bytes {
            let length=core::cmp::min(BUFFER_CONTROL_READ_MAX_BYTES,view.bytes-offset);
            execute(TrapCall::read_buffer_control(block,unsafe{bytes.as_mut_ptr().add(offset)}as u64,offset as u64,length,end)
                .map_err(KernelCallError::Kernel)?).and_then(|r|r.expect_buffer_control_read(length))?;
            offset+=length;
        }
        let input=LaunchEnvironment{reference,view,bytes};input.check()?;Ok(input)
    })();
    execute(TrapCall::close_control_buffer(block).map_err(KernelCallError::Kernel)?).and_then(KernelCallSuccess::expect_empty)?;
    result
}

#[cfg(test)]
mod capture_tests {
    use super::*;
    #[test]
    fn capture_reads_moved_immutable_block_in_bounded_chunks_without_mm_window() {
        let raw=|slot,kind|RawHandle::new(slot,1,kind).unwrap();
        let process=raw(0,HandleType::Process);let clock=raw(2,HandleType::Clock);
        let endpoint=raw(8,HandleType::Endpoint);let la=raw(9,HandleType::LaunchAuthority);
        let descriptor=raw(10,HandleType::Buffer);let invocation=raw(11,HandleType::Invocation);
        let selection=raw(14,HandleType::Buffer);
        let reference=raw(12,HandleType::ServiceReference);let block=raw(13,HandleType::Buffer);
        let scope=shared::caller_user_scope::UserScope{user:17,workspace:2,generation:3,clock_epoch:1,expires:9000};
        let value=[b'x';1024];let value=core::str::from_utf8(&value).unwrap();
        let map=env::Map::empty().set("FOO",Some(value)).unwrap();
        let mut view=env::View{scope,base:0,revision:1,object:[1;32],bytes:env::BLOCK_HEADER+map.bytes().len()};
        let mut canonical=[0;env::BLOCK_MAX];let len=env::encode_block(view,1,&map,&mut canonical).unwrap();
        view.object=shared::raw_store::raw_store_object_id(&canonical[..len]);
        let mut closed_block=false;let mut reads=0;let mut requests=0;
        let result=unsafe{prepare_with(process,clock,endpoint,la,shared::environment_policy::EnvironmentPolicy::CallerView{
            visible_keys:&["FOO"],maximum_block_bytes:env::BLOCK_MAX as u32},AbsoluteDeadline::new(900,1),&mut|call|{
            let decoded=decode_request(call.call()as u64,call.words()).unwrap();
            let words=match decoded {
                DecodedKernelRequest::WaitControl(_)=>[0,1,pack_wait_observation(0,INVOCATION_TERMINAL)],
                DecodedKernelRequest::CapInvoke(r) if r.target==process=>{
                    assert_eq!(r.control.operation(),PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER);
                    let bytes=unsafe{core::slice::from_raw_parts(r.inline_words[0]as *const u8,r.inline_words[1]as usize)};
                    if bytes.starts_with(b"SOSENV01") {
                        let keys=env::Map::parse(bytes,false).unwrap();assert!(keys.is_key_selection());
                        assert_eq!(keys.entries().map(|e|e.key).collect::<alloc::vec::Vec<_>>(),["FOO"]);
                        [selection.raw(),bytes.len()as u64,0]
                    }else{
                        assert_eq!(bytes.len(),InvocationDescriptorHeader::BYTE_LEN+72+HandleAttachment::BYTE_LEN);
                        assert_eq!(u16::from_le_bytes(bytes[10..12].try_into().unwrap()),1);
                        [descriptor.raw(),bytes.len()as u64,0]
                    }
                },
                DecodedKernelRequest::CapInvoke(r) if r.target==endpoint=>{
                    assert_eq!(r.control.operation(),env::CAPTURE_VIEW);assert_eq!(r.control.attachment_count(),1);
                    requests+=1;[invocation.raw(),0,0]
                },
                DecodedKernelRequest::CapInvoke(r) if r.target==invocation&&r.control.operation()==INVOCATION_OPERATION_TAKE_RESULT=>{
                    let mut attachments=[RawHandle::INVALID;MAX_HANDLE_ATTACHMENTS as usize];attachments[..2].copy_from_slice(&[reference,block]);
                    let e=InvocationResultEnvelope{transport_status:KernelStatus::Success,provider_status:0,delivery_status:KernelStatus::Success,
                        result_attachment_count:2,delivered_attachment_count:2,inline_words:[view.revision,view.bytes as u64],attachments};
                    let bytes=unsafe{core::slice::from_raw_parts_mut(r.inline_words[0]as *mut u8,r.inline_words[1]as usize)};
                    [e.encode(bytes).unwrap()as u64,0,0]
                },
                DecodedKernelRequest::CapInvoke(r) if r.target==reference=>{
                    assert_eq!(r.control.operation(),SERVICE_REFERENCE_OPERATION_RESOLVE_ENVIRONMENT_VIEW);
                    let output=unsafe{core::slice::from_raw_parts_mut(r.inline_words[1]as *mut u64,10)};output.copy_from_slice(&view.words());
                    [view.revision,SERVICE_REFERENCE_FACT_BYTES as u64,scope.expires]
                },
                DecodedKernelRequest::CapInvoke(r) if r.target==block&&r.control.operation()==BUFFER_OPERATION_READ_CONTROL=>{
                    let offset=(r.inline_words[1]>>32)as usize;let n=r.inline_words[1]as u32 as usize;
                    assert!(n<=BUFFER_CONTROL_READ_MAX_BYTES);reads+=1;
                    unsafe{core::ptr::copy_nonoverlapping(canonical.as_ptr().add(offset),r.inline_words[0]as *mut u8,n)};
                    [n as u64,0,0]
                },
                DecodedKernelRequest::CapInvoke(r) if r.control.operation()==META_OPERATION_CLOSE=>{
                    if r.target==block{closed_block=true;}[0;3]
                },
                _=>panic!("unexpected capture call"),
            };Ok(KernelCallSuccess{words})
        })}.unwrap();
        assert_eq!(result.bytes,&canonical[..len]);assert_eq!(requests,1);assert!(reads>1&&closed_block);
        assert_eq!(result.reference,reference);
        // A genuine reference's immutable facts must match the exact moved snapshot bytes.
        let mut mismatched=result;mismatched.bytes[len-1]^=1;
        assert!(mismatched.check().is_err());
    }
}
