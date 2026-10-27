//! Ordinary User Action client over the caller's original Namespace view.
//! The original assembler keeps the pinned Process/coordinator and request-key record.
use crate::boot_invocation as io;
use runtime_native::trap::{
    ControlBufferSnapshot, InvocationStartResult, KernelCallError, KernelCallSuccess, TrapCall,
};
use shared::{
    completion_record::{CompletionRecordObservation, COMPLETION_RECORD_BYTES},
    kernel_abi::*,
    namespace::{user_actions::*, DescribeGrantReply, NamespaceStatus},
    native_action::{NativeTargetReference, TARGET_BYTES},
};
pub type Execute<'a> = dyn FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError> + 'a;
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Input,
    Protocol,
    Kernel(KernelCallError),
    Status(NamespaceStatus),
    Unknown(KernelCallError),
    /// No Invocation was published; caller still owns every Move input.
    NotSubmitted(KernelCallError),
}
impl From<KernelCallError> for Error {
    fn from(e: KernelCallError) -> Self {
        Self::Kernel(e)
    }
}
#[derive(Debug, PartialEq, Eq)]
pub struct Observation {
    pub receipt: Receipt,
    pub completion: Option<CompletionRecordObservation>,
}
pub struct Client {
    process: RawHandle,
    namespace: RawHandle,
    clock: RawHandle,
}
impl Client {
    pub fn new(process: RawHandle, namespace: RawHandle, clock: RawHandle) -> Option<Self> {
        for (h, k) in [
            (process, HandleType::Process),
            (namespace, HandleType::Namespace),
            (clock, HandleType::Clock),
        ] {
            if h.decode()?.kind != k {
                return None;
            }
        }
        Some(Self {
            process,
            namespace,
            clock,
        })
    }
    pub fn lease_end(&self, execute: &mut Execute<'_>) -> Result<AbsoluteDeadline, Error> {
        let r = execute(
            TrapCall::namespace_describe_grant(self.namespace).map_err(KernelCallError::Kernel)?,
        )?;
        DescribeGrantReply::from_result_words(r.words)
            .map(|r| r.deadline())
            .map_err(|_| Error::Protocol)
    }
    fn snapshot(
        &self,
        bytes: &[u8],
        page: &mut [u8; 4096],
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<ControlBufferSnapshot, Error> {
        Ok(io::snapshot_public_descriptor(
            self.process,
            bytes,
            page,
            end,
            &mut |c| execute(c),
        )?)
    }
    fn close(&self, h: RawHandle, execute: &mut Execute<'_>) -> Result<(), Error> {
        execute(TrapCall::close_control_buffer(h).map_err(KernelCallError::Kernel)?)?
            .expect_empty()?;
        Ok(())
    }
    fn call(
        &self,
        request: Request,
        page: &mut [u8; 4096],
        execute: &mut Execute<'_>,
    ) -> Result<Reply, Error> {
        let mut descriptor = [0; DESCRIPTOR_MAX];
        let n = request.encode_descriptor(&mut descriptor);
        let before = |e| match e {
            Error::Kernel(e) if request.operation() == USER_LAUNCH => Error::NotSubmitted(e),
            e => e,
        };
        let d = self
            .snapshot(&descriptor[..n], page, request.deadline(), execute)
            .map_err(before)?;
        let started = execute(
            TrapCall::namespace_user_action_start(self.namespace, request, d.handle())
                .map_err(KernelCallError::Kernel)?,
        );
        self.close(d.handle(), execute)?;
        let result = started.map_err(|e| {
            if request.operation() == USER_LAUNCH {
                if matches!(e, KernelCallError::Kernel(_)) {
                    Error::NotSubmitted(e)
                } else {
                    Error::Unknown(e)
                }
            } else {
                Error::Kernel(e)
            }
        })?;
        let invocation = InvocationStartResult::from_call_success(result)
            .map_err(|e| {
                if request.operation() == USER_LAUNCH {
                    Error::Unknown(e)
                } else {
                    Error::Kernel(e)
                }
            })?
            .invocation();
        let result = io::take_terminal(
            invocation,
            request.deadline(),
            self.clock,
            shared::system_boot::ASSEMBLER_CALL_DEADLINE_TICKS,
            &mut |c| execute(c),
        );
        execute(TrapCall::close_invocation(invocation).map_err(KernelCallError::Kernel)?)?
            .expect_empty()?;
        let envelope = result.map_err(|e| {
            if request.operation() == USER_LAUNCH {
                Error::Unknown(e)
            } else {
                Error::Kernel(e)
            }
        })?;
        let reply = Reply::decode(request.operation(), &envelope).map_err(|_| Error::Protocol)?;
        if reply.status != NamespaceStatus::Ok {
            return Err(Error::Status(reply.status));
        }
        Ok(reply)
    }
    fn read(
        &self,
        h: RawHandle,
        bytes: usize,
        page: &mut [u8; 4096],
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<(), Error> {
        let result = (|| {
            let mut offset = 0;
            while offset < bytes {
                let length = (bytes - offset).min(BUFFER_CONTROL_READ_MAX_BYTES);
                execute(
                    TrapCall::read_buffer_control(
                        h,
                        unsafe { page.as_mut_ptr().add(offset) } as u64,
                        offset as u64,
                        length,
                        end,
                    )
                    .map_err(KernelCallError::Kernel)?,
                )?
                .expect_buffer_control_read(length)?;
                offset += length;
            }
            Ok::<(), KernelCallError>(())
        })();
        self.close(h, execute)?;
        result?;
        Ok(())
    }

    /// Returns authority-free exact bytes. Launch still authenticates the original Assembly and
    /// current User scope at the original owner; this receipt is never itself a grant.
    pub fn lookup(
        &self,
        name: &[u8],
        target: &mut [u8; TARGET_BYTES],
        page: &mut [u8; 4096],
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<(), Error> {
        let name_str = core::str::from_utf8(name).map_err(|_| Error::Input)?;
        if !shared::native_action::valid_declaration_key(name_str) {
            return Err(Error::Input);
        }
        let b = self.snapshot(name, page, end, execute)?;
        let request =
            Request::lookup(self.namespace, b.handle(), name.len(), end).ok_or(Error::Input)?;
        let result = self.call(request, page, execute);
        self.close(b.handle(), execute)?;
        let reply = result?;
        self.read(
            reply.snapshot.ok_or(Error::Protocol)?,
            TARGET_BYTES,
            page,
            end,
            execute,
        )?;
        NativeTargetReference::parse(&page[..TARGET_BYTES]).map_err(|_| Error::Protocol)?;
        target.copy_from_slice(&page[..TARGET_BYTES]);
        Ok(())
    }
    /// Submits once. Unknown is resolved only through observe_key for the original key.
    /// After submission the original owner owns all four Move attachments, including rejection
    /// cleanup. Any unknown custody failure exits through the original process owner.
    pub fn launch(
        &self,
        body: &[u8],
        key: u64,
        stdio_cwd: [RawHandle; 4],
        lease_end: AbsoluteDeadline,
        page: &mut [u8; 4096],
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<Receipt, Error> {
        LaunchBody::parse(body).ok_or(Error::Input)?;
        let b = self
            .snapshot(body, page, end, execute)
            .map_err(|e| match e {
                Error::Kernel(e) => Error::NotSubmitted(e),
                e => e,
            })?;
        let request = Request::launch(
            self.namespace,
            b.handle(),
            body.len(),
            key,
            stdio_cwd,
            end,
            lease_end,
        )
        .ok_or(Error::Input)?;
        let result = self.call(request, page, execute).map_err(|e| match e {
            Error::Kernel(e) => Error::Unknown(e),
            Error::Protocol => Error::Unknown(KernelCallError::NonCanonicalSuccess),
            e => e,
        });
        self.close(b.handle(), execute).map_err(|e| match e {
            Error::Kernel(e) => Error::Unknown(e),
            e => e,
        })?;
        result?
            .receipt
            .ok_or(Error::Unknown(KernelCallError::NonCanonicalSuccess))
    }
    pub fn observe_key(
        &self,
        key: u64,
        page: &mut [u8; 4096],
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<Observation, Error> {
        self.observe_words(key, 0, page, end, execute)
    }
    pub fn observe(
        &self,
        r: Receipt,
        page: &mut [u8; 4096],
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<Observation, Error> {
        if r.epoch == 0 {
            return Err(Error::Input);
        }
        self.observe_words(r.operation, r.epoch, page, end, execute)
    }
    fn observe_words(
        &self,
        op: u64,
        epoch: u64,
        page: &mut [u8; 4096],
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<Observation, Error> {
        let r = self.call(
            Request::observe(self.namespace, op, epoch, end).ok_or(Error::Input)?,
            page,
            execute,
        )?;
        let receipt = r.receipt.ok_or(Error::Protocol)?;
        if epoch != 0
            && receipt
                != (Receipt {
                    operation: op,
                    epoch,
                })
        {
            return Err(Error::Protocol);
        }
        let completion = if let Some(h) = r.snapshot {
            self.read(h, COMPLETION_RECORD_BYTES, page, end, execute)?;
            Some(
                CompletionRecordObservation::decode(&page[..COMPLETION_RECORD_BYTES])
                    .map_err(|_| Error::Protocol)?,
            )
        } else {
            None
        };
        Ok(Observation {
            receipt,
            completion,
        })
    }
    pub fn stop(
        &self,
        r: Receipt,
        page: &mut [u8; 4096],
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<(), Error> {
        let reply = self.call(
            Request::stop(self.namespace, r.operation, r.epoch, end).ok_or(Error::Input)?,
            page,
            execute,
        )?;
        if reply.receipt != Some(r) {
            return Err(Error::Protocol);
        }
        Ok(())
    }
}
