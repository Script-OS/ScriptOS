//! Ordinary Native clients for the existing NORMAL VFS and Environment providers.
//! Actual endpoints, MM windows and caller-owned refs are supplied by the original launch;
//! this module has no service registry, allocation owner or authority inferred from paths.
use crate::boot_invocation as io;
use runtime_native::trap::{
    self, InvocationStartResult, KernelCallError, KernelCallSuccess, TrapCall,
};
use shared::{
    environment_service as env, kernel_abi::*, vfs_revision::InodeKind, vfs_service as vfs,
};

pub type Execute<'a> = dyn FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError> + 'a;
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Input,
    Protocol,
    Kernel(KernelCallError),
    Vfs(vfs::Status),
    Environment(env::Status),
}
impl From<KernelCallError> for Error {
    fn from(e: KernelCallError) -> Self {
        Self::Kernel(e)
    }
}
fn kernel(e: KernelStatus) -> Error {
    Error::Kernel(KernelCallError::Kernel(e))
}

/// Acquire one declared, endpoint-bound original MM bulk profile. Request IDs share the caller's
/// original MM stream; `page` must be its exact linker-approved Ordinary RW page.
/// No page may be reused after a transport/custody error except through the original exit owner.
pub fn acquire_window(
    clock: RawHandle,
    mm: RawHandle,
    request: u64,
    profile: BulkBufferProfileKey,
    page: *mut u8,
    execute: &mut Execute<'_>,
) -> Result<RawHandle, KernelCallError> {
    io::acquire_bulk_window(
        clock,
        mm,
        env::CALL_TICKS,
        request,
        profile,
        page as u64,
        vfs::WINDOW as u64,
        &mut |c| execute(c),
    )
}

struct Client {
    process: RawHandle,
    clock: RawHandle,
    endpoint: RawHandle,
    buffer: RawHandle,
    page: *mut u8,
    caller_local_la: RawHandle,
}
impl Client {
    fn new(
        process: RawHandle,
        clock: RawHandle,
        endpoint: RawHandle,
        buffer: RawHandle,
        page: *mut u8,
        caller_local_la: RawHandle,
    ) -> Result<Self, Error> {
        for (h, kind) in [
            (process, HandleType::Process),
            (clock, HandleType::Clock),
            (endpoint, HandleType::Endpoint),
            (buffer, HandleType::Buffer),
        ] {
            if h.decode().is_none_or(|p| p.kind != kind) {
                return Err(Error::Input);
            }
        }
        if page.is_null()
            || page as usize % vfs::WINDOW != 0
            || (caller_local_la != RawHandle::INVALID
                && caller_local_la
                    .decode()
                    .is_none_or(|p| p.kind != HandleType::LaunchAuthority))
        {
            return Err(Error::Input);
        }
        Ok(Self {
            process,
            clock,
            endpoint,
            buffer,
            page,
            caller_local_la,
        })
    }
    fn input(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if bytes.len() > vfs::WINDOW {
            return Err(Error::Input);
        }
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), self.page, bytes.len());
        }
        Ok(())
    }
    fn output(&self, out: &mut [u8], bytes: usize) -> Result<(), Error> {
        if bytes > out.len() || bytes > vfs::WINDOW {
            return Err(Error::Protocol);
        }
        unsafe {
            core::ptr::copy_nonoverlapping(self.page, out.as_mut_ptr(), bytes);
        }
        Ok(())
    }
    fn call(
        &mut self,
        operation: OperationId,
        descriptor: &[u8],
        count: u8,
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<InvocationResultEnvelope, Error> {
        let d = execute(
            TrapCall::snapshot_control_buffer(
                self.process,
                descriptor.as_ptr() as u64,
                descriptor.len() as u64,
                end,
            )
            .map_err(kernel)?,
        )
        .and_then(|r| trap::ControlBufferSnapshot::from_call_success(r, descriptor.len() as u64))?;
        let started = execute(
            TrapCall::endpoint_invoke_start(
                self.endpoint,
                operation,
                0,
                [0; 2],
                d.handle(),
                count,
                end,
            )
            .map_err(kernel)?,
        )
        .and_then(InvocationStartResult::from_call_success);
        execute(TrapCall::close_control_buffer(d.handle()).map_err(kernel)?)
            .and_then(KernelCallSuccess::expect_empty)?;
        let invocation = started?.invocation();
        let result = io::take_terminal(invocation, end, self.clock, env::CALL_TICKS, &mut |c| {
            execute(c)
        });
        execute(TrapCall::close_invocation(invocation).map_err(kernel)?)
            .and_then(KernelCallSuccess::expect_empty)?;
        let r = result?;
        if r.transport_status != KernelStatus::Success {
            return Err(kernel(r.transport_status));
        }
        if r.delivery_status != KernelStatus::Success {
            return Err(kernel(r.delivery_status));
        }
        Ok(r)
    }
}
fn no_refs(r: InvocationResultEnvelope) -> Result<[u64; 2], Error> {
    if r.result_attachment_count != 0 || r.delivered_attachment_count != 0 {
        return Err(Error::Protocol);
    }
    Ok(r.inline_words)
}
fn one_ref(r: InvocationResultEnvelope) -> Result<RawHandle, Error> {
    if r.result_attachment_count != 1
        || r.delivered_attachment_count != 1
        || r.attachments[0]
            .decode()
            .is_none_or(|p| p.kind != HandleType::ServiceReference)
    {
        return Err(Error::Protocol);
    }
    Ok(r.attachments[0])
}
pub fn close_reference(
    reference: RawHandle,
    execute: &mut Execute<'_>,
) -> Result<(), KernelCallError> {
    execute(TrapCall::close_service_reference(reference).map_err(KernelCallError::Kernel)?)
        .and_then(KernelCallSuccess::expect_empty)
}

#[derive(Debug, PartialEq, Eq)]
pub struct Directory {
    reference: RawHandle,
}
impl Directory {
    /// Wrap an existing caller-local capability, such as a transferred cwd reference.
    /// The actual provider rechecks its issuer/interface/User scope on every use.
    pub fn from_reference(reference: RawHandle) -> Result<Self, Error> {
        if reference
            .decode()
            .is_none_or(|p| p.kind != HandleType::ServiceReference)
        {
            return Err(Error::Input);
        }
        Ok(Self { reference })
    }
    pub fn close(self, execute: &mut Execute<'_>) -> Result<(), KernelCallError> {
        close_reference(self.reference, execute)
    }
    pub fn reference(&self) -> RawHandle {
        self.reference
    }
}
#[derive(Debug, PartialEq, Eq)]
pub struct File {
    reference: RawHandle,
    file_id: Option<u64>,
}
impl File {
    /// Provider observation for same-file checks, never an open or authorization selector.
    pub fn file_id(&self) -> Option<u64> {
        self.file_id
    }
    pub fn from_reference(reference: RawHandle) -> Result<Self, Error> {
        if reference
            .decode()
            .is_none_or(|p| p.kind != HandleType::ServiceReference)
        {
            return Err(Error::Input);
        }
        Ok(Self {
            reference,
            file_id: None,
        })
    }
    pub fn close(self, execute: &mut Execute<'_>) -> Result<(), KernelCallError> {
        close_reference(self.reference, execute)
    }
    pub fn reference(&self) -> RawHandle {
        self.reference
    }
}
#[derive(Debug, PartialEq, Eq)]
pub enum Node {
    Directory(Directory),
    File(File),
    Symlink(File),
}
impl Node {
    pub fn reference(&self) -> RawHandle {
        match self {
            Self::Directory(d) => d.reference,
            Self::File(f) | Self::Symlink(f) => f.reference,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectoryCursor {
    pub generation: u64,
    pub ordinal: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectoryPage {
    pub bytes: usize,
    pub next: Option<DirectoryCursor>,
}
/// Packed page entries are `(FileId:u64, name_length:u16, name bytes)`; FileId is observation,
/// never an open selector. Returned `name` borrows only caller-private copied bytes.
pub fn directory_entries(mut bytes: &[u8], mut entry: impl FnMut(u64, &[u8])) -> Result<(), Error> {
    if bytes.len() < 8 {
        return Err(Error::Protocol);
    }
    bytes = &bytes[8..];
    while !bytes.is_empty() {
        if bytes.len() < 10 {
            return Err(Error::Protocol);
        }
        let id = u64::from_le_bytes(bytes[..8].try_into().unwrap());
        let n = u16::from_le_bytes(bytes[8..10].try_into().unwrap()) as usize;
        if n == 0 || id == 0 || n > bytes.len() - 10 {
            return Err(Error::Protocol);
        }
        entry(id, &bytes[10..10 + n]);
        bytes = &bytes[10 + n..];
    }
    Ok(())
}

pub struct VfsClient {
    client: Client,
}
impl VfsClient {
    /// # Safety
    /// `buffer/page` is the exact exclusive live MM window bound to `endpoint`, at least 4096
    /// bytes. It may not alias Rust data during IPC. Only typed provider/Input errors allow reuse;
    /// a Kernel/Protocol error leaves custody/effects to the original process exit owner.
    pub unsafe fn new(
        process: RawHandle,
        clock: RawHandle,
        endpoint: RawHandle,
        buffer: RawHandle,
        page: *mut u8,
        caller_local_la: RawHandle,
    ) -> Result<Self, Error> {
        Ok(Self {
            client: Client::new(process, clock, endpoint, buffer, page, caller_local_la)?,
        })
    }
    fn request(&self, operation: OperationId) -> vfs::Request {
        vfs::Request {
            operation,
            caller_local_la: self.client.caller_local_la,
            buffer: self.client.buffer,
            reference: None,
            other: None,
            buffer_offset: 0,
            bytes: 0,
            offset: 0,
            count: 0,
            flags: 0,
            kind: 0,
            split: 0,
        }
    }
    fn call(
        &mut self,
        r: vfs::Request,
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<InvocationResultEnvelope, Error> {
        let mut b = [0; InvocationDescriptorHeader::BYTE_LEN + 64 + 3 * HandleAttachment::BYTE_LEN];
        let n = r.descriptor(end, &mut b).map_err(|_| Error::Input)?;
        let result = self.client.call(
            r.operation,
            &b[..n],
            vfs::attachment_count(r.operation),
            end,
            execute,
        )?;
        if result.provider_status != 0 {
            no_refs(result)?;
            let s = match result.provider_status {
                1 => vfs::Status::Invalid,
                2 => vfs::Status::Denied,
                3 => vfs::Status::NotFound,
                4 => vfs::Status::Exists,
                5 => vfs::Status::NotDirectory,
                6 => vfs::Status::NotFile,
                7 => vfs::Status::NotEmpty,
                8 => vfs::Status::Conflict,
                9 => vfs::Status::Capacity,
                10 => vfs::Status::ResolutionBudget,
                11 => vfs::Status::Unavailable,
                _ => return Err(Error::Protocol),
            };
            return Err(Error::Vfs(s));
        }
        Ok(result)
    }
    pub fn user_data_root(
        &mut self,
        rights: u64,
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<Directory, Error> {
        let r = vfs::Request {
            count: rights,
            ..self.request(vfs::ROOT)
        };
        let e = self.call(r, end, execute)?;
        if e.inline_words[0] == 0 || e.inline_words[1] != 0 {
            return Err(Error::Protocol);
        }
        Ok(Directory {
            reference: one_ref(e)?,
        })
    }
    /// Resolve an absolute path beneath the real User data root. Relative paths stay
    /// relative to the caller's current directory capability.
    pub fn user_data_relative(path: &[u8]) -> Option<&[u8]> {
        if path == b"/data" {
            Some(b".")
        } else if let Some(relative) = path.strip_prefix(b"/data/") {
            Some(relative)
        } else {
            None
        }
    }
    fn node(e: InvocationResultEnvelope, create_kind: Option<InodeKind>) -> Result<Node, Error> {
        let reference = one_ref(e)?;
        let kind = create_kind.map(|k| k as u64).unwrap_or(e.inline_words[1]);
        if e.inline_words[0] == 0 && (create_kind.is_some() || kind != InodeKind::Directory as u64)
        {
            return Err(Error::Protocol);
        }
        Ok(match kind {
            1 => Node::File(File {
                reference,
                file_id: Some(e.inline_words[0]),
            }),
            2 => Node::Directory(Directory { reference }),
            3 => Node::Symlink(File {
                reference,
                file_id: Some(e.inline_words[0]),
            }),
            _ => return Err(Error::Protocol),
        })
    }
    /// Path lookup is always relative to an actual Directory. Absolute links and dot-dot are
    /// bounded by that capability's root; display/cwd strings alone confer no access.
    pub fn open_path(
        &mut self,
        directory: &Directory,
        path: &[u8],
        rights: u64,
        follow: bool,
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<Node, Error> {
        self.client.input(path)?;
        let r = vfs::Request {
            reference: Some(directory.reference),
            bytes: path.len() as u64,
            count: rights,
            flags: follow as u64,
            ..self.request(vfs::OPEN)
        };
        Self::node(self.call(r, end, execute)?, None)
    }
    pub fn open_directory(
        &mut self,
        directory: &Directory,
        path: &[u8],
        rights: u64,
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<Directory, Error> {
        match self.open_path(directory, path, rights, true, end, execute)? {
            Node::Directory(d) => Ok(d),
            other => {
                close_reference(other.reference(), execute)?;
                Err(Error::Vfs(vfs::Status::NotDirectory))
            }
        }
    }
    pub fn create(
        &mut self,
        directory: &Directory,
        name: &[u8],
        kind: InodeKind,
        body: &[u8],
        rights: u64,
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<Node, Error> {
        if name
            .len()
            .checked_add(body.len())
            .is_none_or(|n| n > vfs::WINDOW)
        {
            return Err(Error::Input);
        }
        self.client.input(name)?;
        unsafe {
            core::ptr::copy_nonoverlapping(
                body.as_ptr(),
                self.client.page.add(name.len()),
                body.len(),
            );
        }
        let r = vfs::Request {
            reference: Some(directory.reference),
            bytes: (name.len() + body.len()) as u64,
            split: name.len() as u64,
            count: rights,
            kind: kind as u64,
            ..self.request(vfs::CREATE)
        };
        Self::node(self.call(r, end, execute)?, Some(kind))
    }
    pub fn mkdir(
        &mut self,
        directory: &Directory,
        name: &[u8],
        rights: u64,
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<Directory, Error> {
        match self.create(
            directory,
            name,
            InodeKind::Directory,
            &[],
            rights,
            end,
            execute,
        )? {
            Node::Directory(d) => Ok(d),
            _ => Err(Error::Protocol),
        }
    }
    pub fn touch(
        &mut self,
        directory: &Directory,
        name: &[u8],
        rights: u64,
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<File, Error> {
        match self.create(directory, name, InodeKind::File, &[], rights, end, execute)? {
            Node::File(f) => Ok(f),
            _ => Err(Error::Protocol),
        }
    }
    pub fn read(
        &mut self,
        file: &File,
        offset: u64,
        out: &mut [u8],
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<usize, Error> {
        self.read_with(vfs::READ, file, offset, out, end, execute)
    }
    pub fn read_link(
        &mut self,
        file: &File,
        out: &mut [u8],
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<usize, Error> {
        self.read_with(vfs::READLINK, file, 0, out, end, execute)
    }
    fn read_with(
        &mut self,
        operation: OperationId,
        file: &File,
        offset: u64,
        out: &mut [u8],
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<usize, Error> {
        let count = out.len().min(vfs::WINDOW);
        let r = vfs::Request {
            reference: Some(file.reference),
            offset,
            count: count as u64,
            ..self.request(operation)
        };
        let w = no_refs(self.call(r, end, execute)?)?;
        let n = usize::try_from(w[0]).map_err(|_| Error::Protocol)?;
        if n > count || w[1] == 0 {
            return Err(Error::Protocol);
        }
        self.client.output(out, n)?;
        Ok(n)
    }
    /// One bounded durable write unit. Return is the actual committed prefix (at most a page);
    /// an unknown result is propagated without claiming rollback or retrying the operation.
    pub fn write(
        &mut self,
        file: &File,
        offset: u64,
        input: &[u8],
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<usize, Error> {
        self.write_with(file, offset, 0, input, end, execute)
    }
    /// One append unit selects current size at the provider's original Head CAS. Unknown
    /// writes are never replayed; successful return is only the actual committed prefix.
    pub fn append(&mut self, file: &File, input: &[u8], end: AbsoluteDeadline,
        execute: &mut Execute<'_>) -> Result<usize, Error> {
        self.write_with(file, 0, vfs::WRITE_APPEND, input, end, execute)
    }
    fn write_with(&mut self, file: &File, offset: u64, flags: u64, input: &[u8],
        end: AbsoluteDeadline, execute: &mut Execute<'_>) -> Result<usize, Error> {
        if input.is_empty() {
            return Ok(0);
        }
        let input = &input[..input.len().min(vfs::WINDOW)];
        self.client.input(input)?;
        let r = vfs::Request {
            reference: Some(file.reference),
            offset,
            flags,
            bytes: input.len() as u64,
            ..self.request(vfs::WRITE)
        };
        let w = no_refs(self.call(r, end, execute)?)?;
        if w[0] == 0 || w[0] > input.len() as u64 || w[1] == 0 {
            return Err(Error::Protocol);
        }
        Ok(w[0] as usize)
    }
    pub fn truncate(
        &mut self,
        file: &File,
        size: u64,
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<(), Error> {
        let r = vfs::Request {
            reference: Some(file.reference),
            offset: size,
            ..self.request(vfs::TRUNCATE)
        };
        let w = no_refs(self.call(r, end, execute)?)?;
        if w[0] != size || w[1] == 0 {
            return Err(Error::Protocol);
        }
        Ok(())
    }
    pub fn rename(
        &mut self,
        from: &Directory,
        name: &[u8],
        to: &Directory,
        new_name: &[u8],
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<(), Error> {
        if name
            .len()
            .checked_add(new_name.len())
            .is_none_or(|n| n > vfs::WINDOW)
        {
            return Err(Error::Input);
        }
        self.client.input(name)?;
        unsafe {
            core::ptr::copy_nonoverlapping(
                new_name.as_ptr(),
                self.client.page.add(name.len()),
                new_name.len(),
            );
        }
        let r = vfs::Request {
            reference: Some(from.reference),
            other: Some(to.reference),
            bytes: (name.len() + new_name.len()) as u64,
            split: name.len() as u64,
            ..self.request(vfs::RENAME)
        };
        let w = no_refs(self.call(r, end, execute)?)?;
        if w[0] == 0 || w[1] == 0 {
            return Err(Error::Protocol);
        }
        Ok(())
    }
    pub fn unlink(
        &mut self,
        directory: &Directory,
        name: &[u8],
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<(), Error> {
        self.client.input(name)?;
        let r = vfs::Request {
            reference: Some(directory.reference),
            bytes: name.len() as u64,
            ..self.request(vfs::UNLINK)
        };
        let w = no_refs(self.call(r, end, execute)?)?;
        if w[0] != 0 || w[1] == 0 {
            return Err(Error::Protocol);
        }
        Ok(())
    }
    pub fn list(
        &mut self,
        directory: &Directory,
        cursor: Option<DirectoryCursor>,
        out: &mut [u8],
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<DirectoryPage, Error> {
        if out.len() < vfs::WINDOW {
            return Err(Error::Input);
        }
        let r = vfs::Request {
            reference: Some(directory.reference),
            kind: cursor.map_or(0, |c| c.generation),
            offset: cursor.map_or(0, |c| c.ordinal),
            ..self.request(vfs::LIST)
        };
        let w = no_refs(self.call(r, end, execute)?)?;
        let n = usize::try_from(w[0]).map_err(|_| Error::Protocol)?;
        self.client.output(out, n)?;
        directory_entries(&out[..n], |_, _| {})?;
        let generation = u64::from_le_bytes(out[..8].try_into().unwrap());
        if generation == 0
            || cursor.is_some_and(|c| c.generation != generation)
            || (w[1] != u64::MAX && w[1] <= r.offset)
        {
            return Err(Error::Protocol);
        }
        Ok(DirectoryPage {
            bytes: n,
            next: (w[1] != u64::MAX).then_some(DirectoryCursor {
                generation,
                ordinal: w[1],
            }),
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct EnvironmentSession {
    reference: RawHandle,
    pub base_revision: u64,
    pub revision: u64,
}
impl EnvironmentSession {
    pub fn from_reference(reference:RawHandle)->Result<Self,Error>{
        if reference.decode().is_none_or(|p|p.kind!=HandleType::ServiceReference){return Err(Error::Input);}
        Ok(Self{reference,base_revision:0,revision:0})
    }
    pub fn reference(&self)->RawHandle{self.reference}
    pub fn close(&mut self,execute:&mut Execute<'_>)->Result<(),KernelCallError>{
        if self.reference!=RawHandle::INVALID {close_reference(self.reference,execute)?;self.reference=RawHandle::INVALID;}Ok(())
    }
}
#[derive(Debug, PartialEq, Eq)]
pub struct EnvironmentView {
    pub reference: RawHandle,
    pub view: env::View,
}
impl EnvironmentView {
    pub fn close(self, execute: &mut Execute<'_>) -> Result<(), KernelCallError> {
        close_reference(self.reference, execute)
    }
}
pub struct EnvironmentClient {
    client: Client,
}
impl EnvironmentClient {
    /// # Safety
    /// Same MM window/custody contract as `VfsClient::new`, bound to the actual Env endpoint.
    pub unsafe fn new(
        process: RawHandle,
        clock: RawHandle,
        endpoint: RawHandle,
        buffer: RawHandle,
        page: *mut u8,
        caller_local_la: RawHandle,
    ) -> Result<Self, Error> {
        Ok(Self {
            client: Client::new(process, clock, endpoint, buffer, page, caller_local_la)?,
        })
    }
    fn request(&self, operation: OperationId) -> env::Request {
        env::Request {
            operation,
            action: 0,
            offset: 0,
            bytes: 0,
            expected: 0,
            caller_local_la: self.client.caller_local_la,
            id: [0; 32],
            buffer: self.client.buffer,
            view: None,
        }
    }
    fn call(
        &mut self,
        r: env::Request,
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<InvocationResultEnvelope, Error> {
        let mut b = [0; InvocationDescriptorHeader::BYTE_LEN + 72 + 2 * HandleAttachment::BYTE_LEN];
        let n = r.descriptor(end, &mut b).map_err(|_| Error::Input)?;
        let result = self.client.call(
            r.operation,
            &b[..n],
            if r.view.is_some() { 2 } else { 1 },
            end,
            execute,
        )?;
        if result.provider_status != 0 {
            no_refs(result)?;
            let s = match result.provider_status {
                1 => env::Status::Invalid,
                2 => env::Status::Denied,
                3 => env::Status::Conflict,
                4 => env::Status::Capacity,
                5 => env::Status::Unavailable,
                6 => env::Status::NotFound,
                _ => return Err(Error::Protocol),
            };
            return Err(Error::Environment(s));
        }
        Ok(result)
    }
    fn session(
        &mut self, reference:RawHandle, action:u64, expected:u64, input:&[u8],
        end:AbsoluteDeadline, execute:&mut Execute<'_>,
    )->Result<EnvironmentSession,Error>{
        self.client.input(input)?;
        let r=env::Request{action,expected,bytes:input.len()as u64,view:Some(reference),..self.request(env::SESSION)};
        let w=no_refs(self.call(r,end,execute)?)?;
        if (action==5)!=(w[1]==0) || ((2..=4).contains(&action)&&expected.checked_add(1)!=Some(w[1])) {return Err(Error::Protocol);}
        Ok(EnvironmentSession{reference,base_revision:w[0],revision:w[1]})
    }
    pub fn open(&mut self,end:AbsoluteDeadline,execute:&mut Execute<'_>)->Result<EnvironmentSession,Error>{
        let result=self.call(self.request(env::OPEN_SESSION),end,execute)?;
        let reference=one_ref(result)?;
        if result.inline_words[1]==0 {close_reference(reference,execute)?;return Err(Error::Protocol);}
        Ok(EnvironmentSession{reference,base_revision:result.inline_words[0],revision:result.inline_words[1]})
    }
    /// Fresh readonly/commit authority for this exact current Session, never a new Open.
    pub fn share_session(&mut self,session:&EnvironmentSession,end:AbsoluteDeadline,
        execute:&mut Execute<'_>)->Result<RawHandle,Error>{
        let r=env::Request{view:Some(session.reference),..self.request(env::SHARE_SESSION)};
        let result=self.call(r,end,execute)?;
        let reference=one_ref(result)?;
        if result.inline_words[0]==0||result.inline_words[1]!=0 {close_reference(reference,execute)?;return Err(Error::Protocol);}
        Ok(reference)
    }
    pub fn set(
        &mut self,
        session: &mut EnvironmentSession,
        key: &str,
        value: &str,
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<(), Error> {
        let map = env::Map::empty()
            .set(key, Some(value))
            .map_err(|_| Error::Input)?;
        let next = self.session(session.reference, 2, session.revision, map.bytes(), end, execute)?;
        *session = next;
        Ok(())
    }
    pub fn unset(
        &mut self,
        session: &mut EnvironmentSession,
        key: &str,
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<(), Error> {
        if !env::valid_key(key) {
            return Err(Error::Input);
        }
        let next = self.session(session.reference, 3, session.revision, key.as_bytes(), end, execute)?;
        *session = next;
        Ok(())
    }
    pub fn reload(
        &mut self,
        session: &mut EnvironmentSession,
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<(), Error> {
        let next = self.session(session.reference, 4, session.revision, &[], end, execute)?;
        *session = next;
        Ok(())
    }
    pub fn logout(
        &mut self,
        session: &mut EnvironmentSession,
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<(), Error> {
        let next = self.session(session.reference, 5, session.revision, &[], end, execute)?;
        *session = next;
        Ok(())
    }
    pub fn create_view(
        &mut self,
        session:&EnvironmentSession,
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<EnvironmentView, Error> {
        let e = self.call(env::Request{view:Some(session.reference),..self.request(env::CREATE_VIEW)}, end, execute)?;
        let reference = one_ref(e)?;
        let mut facts = [0; 10];
        let result = execute(
            TrapCall::service_reference_resolve_environment(
                reference,
                facts.as_mut_ptr() as u64,
                end,
            )
            .map_err(kernel)?,
        )
        .and_then(trap::environment_view_from_call_success);
        let (revision, expires) = match result {
            Ok(r) => r,
            Err(e) => {
                close_reference(reference, execute)?;
                return Err(e.into());
            }
        };
        let view = env::View::from_words(facts, expires).ok_or(Error::Protocol)?;
        if revision != view.revision || e.inline_words != [revision, view.bytes as u64] {
            return Err(Error::Protocol);
        }
        Ok(EnvironmentView { reference, view })
    }
    pub fn read_view(
        &mut self,
        view: &EnvironmentView,
        out: &mut [u8],
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<env::Map, Error> {
        if out.len() < view.view.bytes {
            return Err(Error::Input);
        }
        let r = env::Request {
            view: Some(view.reference),
            ..self.request(env::READ_VIEW)
        };
        let w = no_refs(self.call(r, end, execute)?)?;
        if w != [view.view.bytes as u64, view.view.revision] {
            return Err(Error::Protocol);
        }
        self.client.output(out, view.view.bytes)?;
        env::check_block(view.view, &out[..view.view.bytes]).map_err(|_| Error::Protocol)
    }
    /// Read current owner state after an external commit; this is not a local overlay mirror.
    pub fn refresh_session(&mut self,session:&mut EnvironmentSession,out:&mut[u8],end:AbsoluteDeadline,
        execute:&mut Execute<'_>)->Result<env::Map,Error>{
        let view=self.create_view(session,end,execute)?;
        let result=self.read_view(&view,out,end,execute);
        let base=view.view.base;
        view.close(execute)?;
        let map=result?;
        let revision=u64::from_le_bytes(out[56..64].try_into().unwrap());
        if revision==0 {return Err(Error::Protocol);}
        session.base_revision=base;session.revision=revision;Ok(map)
    }
    /// Uses the caller's original operation ID, expected base and exact full canonical map.
    /// An unknown result must retain these inputs; this client never invents a second commit.
    pub fn commit_base(
        &mut self,
        session:&EnvironmentSession,
        id: [u8; 32],
        expected: u64,
        map: &env::Map,
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<u64, Error> {
        env::Map::parse(map.bytes(), false).map_err(|_| Error::Input)?;
        self.client.input(map.bytes())?;
        let r = env::Request {
            id,
            expected,
            bytes: map.bytes().len() as u64,
            view:Some(session.reference),
            ..self.request(env::COMMIT_BASE)
        };
        let w = no_refs(self.call(r, end, execute)?)?;
        if w[0] != expected.checked_add(1).ok_or(Error::Input)? || w[1] != 0 {
            return Err(Error::Protocol);
        }
        Ok(w[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{collections::VecDeque, vec::Vec};
    #[repr(align(4096))]
    struct Page([u8; 4096]);
    fn h(slot: u32, kind: HandleType) -> RawHandle {
        RawHandle::new(slot, 1, kind).unwrap()
    }
    struct Step {
        endpoint: RawHandle,
        operation: OperationId,
        words: [u64; 2],
        reference: Option<RawHandle>,
        status: u32,
        transport: KernelStatus,
        output: &'static [u8],
    }
    struct Driver {
        steps: VecDeque<Step>,
        descriptor: Vec<u8>,
        vfs_page: *mut u8,
        env_page: *mut u8,
        starts: usize,
        closed: usize,
        ref_closes: usize,
    }
    impl Driver {
        fn call(&mut self, c: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
            let success = |words| Ok(KernelCallSuccess { words });
            match decode_request(c.call() as u64, c.words()).unwrap() {
                DecodedKernelRequest::WaitControl(_) => {
                    success([0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)])
                }
                DecodedKernelRequest::CapInvoke(cap) if cap.target == h(0, HandleType::Process) => {
                    assert_eq!(
                        cap.control.operation(),
                        PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER
                    );
                    self.descriptor = unsafe {
                        core::slice::from_raw_parts(
                            cap.inline_words[0] as *const u8,
                            cap.inline_words[1] as usize,
                        )
                    }
                    .to_vec();
                    success([h(50, HandleType::Buffer).raw(), cap.inline_words[1], 0])
                }
                DecodedKernelRequest::CapInvoke(cap) if cap.control.mode() == InvokeMode::Start => {
                    let step = self.steps.front().unwrap();
                    assert_eq!(cap.target, step.endpoint);
                    assert_eq!(cap.control.operation(), step.operation);
                    let header = InvocationDescriptorHeader::from_le_bytes(
                        self.descriptor[..32].try_into().unwrap(),
                    );
                    assert!(header.has_valid_fixed_fields());
                    assert_eq!(header.flags, 0);
                    let word = |i: usize| {
                        u64::from_le_bytes(
                            self.descriptor[32 + i * 8..40 + i * 8].try_into().unwrap(),
                        )
                    };
                    let at = header.attachments_offset as usize;
                    let attachment = |i: usize| {
                        HandleAttachment::from_le_bytes(
                            self.descriptor[at + i * HandleAttachment::BYTE_LEN
                                ..at + (i + 1) * HandleAttachment::BYTE_LEN]
                                .try_into()
                                .unwrap(),
                        )
                    };
                    let buffer = attachment(0);
                    assert_eq!(buffer.transfer_mode, TransferMode::Borrow as u8);
                    assert_eq!(buffer.rights, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE);
                    let page = if cap.target == h(6, HandleType::Endpoint) {
                        assert_eq!(word(0), 0);
                        assert_eq!(buffer.handle, h(24, HandleType::Buffer));
                        if step.operation == vfs::CREATE {
                            assert_eq!(attachment(1).handle, h(70, HandleType::ServiceReference));
                        }
                        if matches!(step.operation, vfs::READ | vfs::WRITE) {
                            assert_eq!(attachment(1).handle, h(71, HandleType::ServiceReference));
                            assert_eq!(attachment(1).transfer_mode, TransferMode::Borrow as u8);
                        }
                        if step.operation == vfs::WRITE {
                            assert_eq!(
                                unsafe { core::slice::from_raw_parts(self.vfs_page, 6) },
                                b"hello!"
                            );
                        }
                        self.vfs_page
                    } else {
                        assert_eq!(word(4), 0);
                        assert_eq!(buffer.handle, h(25, HandleType::Buffer));
                        if word(0) == 2 {
                            assert_eq!(word(3), 1);
                            let map = env::Map::parse(
                                unsafe {
                                    core::slice::from_raw_parts(self.env_page, word(2) as usize)
                                },
                                false,
                            )
                            .unwrap();
                            let entry = map.entries().next().unwrap();
                            assert_eq!((entry.key, entry.value), ("FOO", Some("bar")));
                        }
                        if word(0) == 5 {
                            assert_eq!(word(3), 2);
                        }
                        self.env_page
                    };
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            step.output.as_ptr(),
                            page,
                            step.output.len(),
                        );
                    }
                    self.starts += 1;
                    success([h(60, HandleType::Invocation).raw(), 0, 0])
                }
                DecodedKernelRequest::CapInvoke(cap)
                    if cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT =>
                {
                    let step = self.steps.front().unwrap();
                    let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
                    let n = if let Some(r) = step.reference {
                        attachments[0] = r;
                        1
                    } else {
                        0
                    };
                    let e = InvocationResultEnvelope {
                        transport_status: step.transport,
                        provider_status: step.status,
                        delivery_status: KernelStatus::Success,
                        result_attachment_count: n,
                        delivered_attachment_count: n,
                        inline_words: step.words,
                        attachments,
                    };
                    let out = unsafe {
                        core::slice::from_raw_parts_mut(
                            cap.inline_words[0] as *mut u8,
                            cap.inline_words[1] as usize,
                        )
                    };
                    success([e.encode(out).unwrap() as u64, 0, 0])
                }
                DecodedKernelRequest::CapInvoke(cap)
                    if cap.control.operation() == META_OPERATION_CLOSE =>
                {
                    match cap.target.decode().unwrap().kind {
                        HandleType::Invocation => {
                            self.steps.pop_front().unwrap();
                            self.closed += 1;
                        }
                        HandleType::ServiceReference => self.ref_closes += 1,
                        HandleType::Buffer => {}
                        _ => panic!("unexpected close"),
                    }
                    success([0; 3])
                }
                _ => panic!("unexpected client trap"),
            }
        }
    }
    #[test]
    fn actual_client_protocol_keeps_refs_windows_and_conflict_revision_and_never_replays_unknown() {
        // Controlled canonical terminal replies exercise actual descriptors/SDK calls, not Guest
        // provider authorization or storage execution (those belong to the real Kernel/Raw owners).
        let mut vp = Page([0; 4096]);
        let mut ep = Page([0; 4096]);
        let vf = h(6, HandleType::Endpoint);
        let en = h(7, HandleType::Endpoint);
        let step = |endpoint, operation, words, reference, status, transport, output| Step {
            endpoint,
            operation,
            words,
            reference,
            status,
            transport,
            output,
        };
        let mut driver = Driver {
            descriptor: Vec::new(),
            vfs_page: vp.0.as_mut_ptr(),
            env_page: ep.0.as_mut_ptr(),
            starts: 0,
            closed: 0,
            ref_closes: 0,
            steps: VecDeque::from([
                step(
                    vf,
                    vfs::ROOT,
                    [1, 0],
                    Some(h(70, HandleType::ServiceReference)),
                    0,
                    KernelStatus::Success,
                    &[],
                ),
                step(
                    vf,
                    vfs::CREATE,
                    [1, 2],
                    Some(h(71, HandleType::ServiceReference)),
                    0,
                    KernelStatus::Success,
                    &[],
                ),
                step(vf, vfs::WRITE, [2, 3], None, 0, KernelStatus::Success, &[]),
                step(vf, vfs::READ, [2, 3], None, 0, KernelStatus::Success, b"hi"),
                step(
                    en,
                    env::SESSION,
                    [0, 1],
                    None,
                    0,
                    KernelStatus::Success,
                    &[],
                ),
                step(
                    en,
                    env::SESSION,
                    [0, 0],
                    None,
                    env::Status::Conflict as u32,
                    KernelStatus::Success,
                    &[],
                ),
                step(
                    en,
                    env::SESSION,
                    [0, 2],
                    None,
                    0,
                    KernelStatus::Success,
                    &[],
                ),
                step(
                    en,
                    env::SESSION,
                    [0, 0],
                    None,
                    0,
                    KernelStatus::Success,
                    &[],
                ),
                step(
                    vf,
                    vfs::WRITE,
                    [0, 0],
                    None,
                    0,
                    KernelStatus::DeadlineExceeded,
                    &[],
                ),
            ]),
        };
        let mut vfs = unsafe {
            VfsClient::new(
                h(0, HandleType::Process),
                h(2, HandleType::Clock),
                vf,
                h(24, HandleType::Buffer),
                vp.0.as_mut_ptr(),
                RawHandle::INVALID,
            )
        }
        .unwrap();
        let mut env = unsafe {
            EnvironmentClient::new(
                h(0, HandleType::Process),
                h(2, HandleType::Clock),
                en,
                h(25, HandleType::Buffer),
                ep.0.as_mut_ptr(),
                RawHandle::INVALID,
            )
        }
        .unwrap();
        let end = AbsoluteDeadline::new(1000, 1);
        let mut execute = |c| driver.call(c);
        let root = vfs
            .user_data_root(vfs::ALL_RIGHTS, end, &mut execute)
            .unwrap();
        let file = vfs
            .touch(&root, b"a", vfs::ALL_RIGHTS, end, &mut execute)
            .unwrap();
        assert_eq!(
            vfs.write(&file, 0, b"hello!", end, &mut execute).unwrap(),
            2
        );
        let mut out = [0xa5; 4];
        assert_eq!(vfs.read(&file, 0, &mut out, end, &mut execute).unwrap(), 2);
        assert_eq!(out, [b'h', b'i', 0xa5, 0xa5]);
        let mut session = env.open(end, &mut execute).unwrap();
        assert_eq!(
            env.set(&mut session, "FOO", "bar", end, &mut execute),
            Err(Error::Environment(env::Status::Conflict))
        );
        assert_eq!(session.revision, 1);
        env.set(&mut session, "FOO", "bar", end, &mut execute)
            .unwrap();
        assert_eq!(session.revision, 2);
        env.logout(&mut session, end, &mut execute).unwrap();
        assert_eq!(session.revision, 0);
        // Unknown mutation is the last business call; only original handle cleanup follows.
        assert_eq!(
            vfs.write(&file, 0, b"hello!", end, &mut execute),
            Err(Error::Kernel(KernelCallError::Kernel(
                KernelStatus::DeadlineExceeded
            )))
        );
        root.close(&mut execute).unwrap();
        file.close(&mut execute).unwrap();
        drop(execute);
        assert!(driver.steps.is_empty());
        assert_eq!((driver.starts, driver.closed, driver.ref_closes), (9, 9, 2));
    }
}
