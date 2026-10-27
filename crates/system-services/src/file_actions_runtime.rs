//! Ordinary File Actions over the actual transferred cwd and the existing Native VFS client.
use crate::{
    boot_invocation as io, shell_runtime as streams,
    workspace_client::{self, Directory, File, Node, VfsClient},
};
use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
use shared::{
    byte_stream::*,
    file_actions::{self, Command},
    kernel_abi::*,
    vfs_service as vfs,
};
type Execute<'a> = dyn FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError> + 'a;
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Usage,
    Client(workspace_client::Error),
    Kernel(KernelCallError),
    SameFile,
}
impl From<workspace_client::Error> for Error {
    fn from(e: workspace_client::Error) -> Self {
        Self::Client(e)
    }
}
impl From<KernelCallError> for Error {
    fn from(e: KernelCallError) -> Self {
        Self::Kernel(e)
    }
}
pub struct State {
    work: [u8; 4096],
    pub committed: u64,
}
impl State {
    pub const fn new() -> Self {
        Self {
            work: [0; 4096],
            committed: 0,
        }
    }
}
fn end(execute: &mut Execute<'_>) -> Result<AbsoluteDeadline, KernelCallError> {
    io::deadline(
        file_actions::initial_handles()[2],
        vfs::CALL_TICKS,
        &mut |c| execute(c),
    )
}
fn read_stdin(
    out: &mut [u8],
    control: &mut [u8; 4096],
    execute: &mut Execute<'_>,
) -> Result<usize, KernelCallError> {
    let input = file_actions::initial_handles()[3];
    loop {
        let r = execute(
            TrapCall::byte_source_read(input, out.as_mut_ptr() as u64, out.len() as u64)
                .map_err(KernelCallError::Kernel)?,
        )?;
        let r = ByteIoResult::from_read_words(r.words, out.len() as u64)
            .ok_or(KernelCallError::NonCanonicalSuccess)?;
        match r.kind {
            ByteIoOutcomeKind::Bytes if r.count != 0 => return Ok(r.count as usize),
            ByteIoOutcomeKind::EndOfFile => return Ok(0),
            ByteIoOutcomeKind::WouldBlock => streams::wait(
                input,
                r.readiness_sequence,
                BYTE_SOURCE_READABLE | BYTE_SOURCE_EOF,
                control,
                execute,
            )?,
            _ => return Err(KernelCallError::NonCanonicalSuccess),
        }
    }
}
fn file(node: Node, execute: &mut Execute<'_>) -> Result<File, Error> {
    match node {
        Node::File(f) => Ok(f),
        other => {
            workspace_client::close_reference(other.reference(), execute)?;
            Err(workspace_client::Error::Vfs(vfs::Status::NotFile).into())
        }
    }
}
fn path_base<'r, 'p>(
    cwd: &'r Directory,
    root: &'r Directory,
    path: &'p [u8],
) -> Result<(&'r Directory, &'p [u8]), Error> {
    if let Some(relative) = workspace_client::VfsClient::user_data_relative(path) {
        Ok((root, relative))
    } else if path.starts_with(b"/") {
        Err(workspace_client::Error::Vfs(vfs::Status::NotFound).into())
    } else {
        Ok((cwd, path))
    }
}
fn open_file(
    vfs: &mut VfsClient,
    root: &Directory,
    cwd: &Directory,
    path: &str,
    rights: u64,
    execute: &mut Execute<'_>,
) -> Result<File, Error> {
    let (base, path) = path_base(cwd, root, path.as_bytes())?;
    file(
        vfs.open_path(base, path, rights, true, end(execute)?, execute)?,
        execute,
    )
}
fn parent<'a>(
    vfs: &mut VfsClient,
    root: &Directory,
    cwd: &Directory,
    path: &'a str,
    execute: &mut Execute<'_>,
) -> Result<(Directory, &'a [u8]), Error> {
    let path = path.as_bytes();
    let (base, path) = path_base(cwd, root, path)?;
    if path.is_empty() || path.ends_with(b"/") {
        return Err(Error::Usage);
    }
    let split = path.iter().rposition(|b| *b == b'/');
    let (directory, name) = match split {
        None => (&b"."[..], path),
        Some(0) => (&b"/"[..], &path[1..]),
        Some(i) => (&path[..i], &path[i + 1..]),
    };
    Ok((
        vfs.open_directory(base, directory, vfs::WRITE_RIGHT, end(execute)?, execute)?,
        name,
    ))
}
fn destination(
    vfs: &mut VfsClient,
    root: &Directory,
    cwd: &Directory,
    path: &str,
    execute: &mut Execute<'_>,
) -> Result<File, Error> {
    match open_file(vfs, root, cwd, path, vfs::WRITE_RIGHT, execute) {
        Ok(f) => Ok(f),
        Err(Error::Client(workspace_client::Error::Vfs(vfs::Status::NotFound))) => {
            let (directory, name) = parent(vfs, root, cwd, path, execute)?;
            let result = vfs.touch(&directory, name, vfs::WRITE_RIGHT, end(execute)?, execute);
            directory.close(execute)?;
            file(Node::File(result?), execute)
        }
        Err(e) => Err(e),
    }
}
fn write_bytes(
    vfs: &mut VfsClient,
    file: &File,
    mut bytes: &[u8],
    offset: &mut u64,
    committed: &mut u64,
    execute: &mut Execute<'_>,
) -> Result<(), Error> {
    while !bytes.is_empty() {
        let n = vfs.write(file, *offset, bytes, end(execute)?, execute)?;
        *offset = offset.checked_add(n as u64).ok_or(Error::Usage)?;
        *committed = committed.checked_add(n as u64).ok_or(Error::Usage)?;
        bytes = &bytes[n..];
    }
    Ok(())
}
fn known(error: &Error) -> bool {
    matches!(
        error,
        Error::Usage
            | Error::SameFile
            | Error::Client(
                workspace_client::Error::Input
                    | workspace_client::Error::Vfs(_)
                    | workspace_client::Error::Environment(_)
            )
    )
}
/// # Safety
/// `page` is the exact exclusive MM profile1 Ordinary RW window for this process's VFS slot6.
/// The cwd is the real transferred slot9 ServiceReference; no display path can substitute it.
pub unsafe fn run(
    state: &mut State,
    args: &[&str],
    page: *mut u8,
    control: &mut [u8; 4096],
    execute: &mut Execute<'_>,
) -> Result<(), Error> {
    state.committed = 0;
    let h = file_actions::initial_handles();
    let command = args
        .first()
        .and_then(|n| Command::parse(n))
        .ok_or(Error::Usage)?;
    let profile = BulkBufferProfileKey::new(1).unwrap();
    let buffer = workspace_client::acquire_window(h[2], h[8], 1, profile, page, execute)?;
    let mut vfs = unsafe { VfsClient::new(h[0], h[2], h[6], buffer, page, RawHandle::INVALID) }?;
    let cwd = Directory::from_reference(h[9])?;
    streams::ready(control, execute)?;
    let result = (|| {
        if args.len() == 2 && args[1] == "--help" {
            return streams::write(h[4], command.usage(), control, execute).map_err(Into::into);
        }
        if !command.valid(args.len()) || command==Command::Ln && args[1]!="-s" { return Err(Error::Usage); }
        let path_count = if matches!(command, Command::Cp | Command::Mv) { 2 } else { 1 };
        let path_start = if command==Command::Ln {3}else{1};
        let root = if args.iter().skip(path_start).take(path_count)
            .any(|path| VfsClient::user_data_relative(path.as_bytes()).is_some()) {
            Some(vfs.user_data_root(vfs::ALL_RIGHTS, end(execute)?, execute)?)
        } else { None };
        let result = command_run(state, command, args, &mut vfs,
            root.as_ref().unwrap_or(&cwd), &cwd, control, execute);
        if result.as_ref().err().is_none_or(known) {
            if let Some(root) = root { root.close(execute)?; }
        }
        result
    })();
    if result.as_ref().err().is_none_or(known) {
        cwd.close(execute)?;
        execute(TrapCall::close_control_buffer(buffer).map_err(KernelCallError::Kernel)?)
            .and_then(KernelCallSuccess::expect_empty)?;
    }
    result
}
fn command_run(
    state: &mut State,
    command: Command,
    args: &[&str],
    vfs: &mut VfsClient,
    root: &Directory,
    cwd: &Directory,
    control: &mut [u8; 4096],
    execute: &mut Execute<'_>,
) -> Result<(), Error> {
    let h = file_actions::initial_handles();
    match command {
        Command::Ls => {
            let path = args.get(1).unwrap_or(&".").as_bytes();
            let (base, path) = path_base(cwd, root, path)?;
            let directory =
                vfs.open_directory(base, path, vfs::READ_RIGHT, end(execute)?, execute)?;
            let result = (|| {
                let mut cursor = None;
                loop {
                    let batch =
                        vfs.list(&directory, cursor, &mut state.work, end(execute)?, execute)?;
                    let mut io_error = None;
                    workspace_client::directory_entries(&state.work[..batch.bytes], |_, name| {
                        if io_error.is_none() {
                            io_error = streams::write(h[4], name, control, execute)
                                .and_then(|()| streams::write(h[4], b"\n", control, execute))
                                .err();
                        }
                    })?;
                    if let Some(e) = io_error {
                        return Err(Error::Kernel(e));
                    }
                    cursor = batch.next;
                    if cursor.is_none() {
                        break;
                    }
                }
                Ok(())
            })();
            if result.as_ref().err().is_none_or(known) {
                directory.close(execute)?;
            }
            result
        }
        Command::Cat => {
            if args.len() == 1 {
                loop {
                    let n = read_stdin(&mut state.work, control, execute)?;
                    if n == 0 {
                        break;
                    }
                    streams::write(h[4], &state.work[..n], control, execute)?;
                }
                return Ok(());
            }
            let source = open_file(vfs, root, cwd, args[1], vfs::READ_RIGHT, execute)?;
            let result = (|| {
                let mut offset = 0u64;
                loop {
                    let n = vfs.read(&source, offset, &mut state.work, end(execute)?, execute)?;
                    if n == 0 {
                        break;
                    }
                    streams::write(h[4], &state.work[..n], control, execute)?;
                    offset = offset.checked_add(n as u64).ok_or(Error::Usage)?;
                }
                Ok(())
            })();
            if result.as_ref().err().is_none_or(known) {
                source.close(execute)?;
            }
            result
        }
        Command::Mkdir | Command::Touch | Command::Ln => {
            let path=if command==Command::Ln {args[3]}else{args[1]};
            let (directory, name) = parent(vfs, root, cwd, path, execute)?;
            let result = if command == Command::Mkdir {
                vfs.mkdir(&directory, name, vfs::WRITE_RIGHT, end(execute)?, execute)
                    .map(|d| Node::Directory(d))
            } else if command==Command::Ln {
                vfs.create(&directory, name, shared::vfs_revision::InodeKind::Symlink,
                    args[2].as_bytes(), vfs::WRITE_RIGHT, end(execute)?, execute)
            } else {
                match vfs.touch(&directory, name, vfs::WRITE_RIGHT, end(execute)?, execute) {
                    Ok(f) => Ok(Node::File(f)),
                    Err(workspace_client::Error::Vfs(vfs::Status::Exists)) => vfs.open_path(
                        &directory,
                        name,
                        vfs::WRITE_RIGHT,
                        true,
                        end(execute)?,
                        execute,
                    ),
                    Err(e) => Err(e),
                }
            };
            let result = result.map_err(Into::into).and_then(|node| {
                if command == Command::Touch {
                    let f = file(node, execute)?;
                    f.close(execute)?;
                } else {
                    workspace_client::close_reference(node.reference(), execute)?;
                }
                Ok(())
            });
            if result.as_ref().err().is_none_or(known) {
                directory.close(execute)?;
            }
            result
        }
        Command::Write => {
            let target = destination(vfs, root, cwd, args[1], execute)?;
            let result = (|| {
                vfs.truncate(&target, 0, end(execute)?, execute)?;
                let mut offset = 0;
                if let Some(text) = args.get(2) {
                    write_bytes(
                        vfs,
                        &target,
                        text.as_bytes(),
                        &mut offset,
                        &mut state.committed,
                        execute,
                    )?;
                } else {
                    loop {
                        let n = read_stdin(&mut state.work, control, execute)?;
                        if n == 0 {
                            break;
                        }
                        write_bytes(
                            vfs,
                            &target,
                            &state.work[..n],
                            &mut offset,
                            &mut state.committed,
                            execute,
                        )?;
                    }
                }
                Ok(())
            })();
            if result.as_ref().err().is_none_or(known) {
                target.close(execute)?;
            }
            result
        }
        Command::Cp => {
            let source = open_file(vfs, root, cwd, args[1], vfs::READ_RIGHT, execute)?;
            let result = (|| {
                let target = destination(vfs, root, cwd, args[2], execute)?;
                let copy = (|| {
                    if source.file_id().is_some() && source.file_id() == target.file_id() {
                        return Err(Error::SameFile);
                    }
                    vfs.truncate(&target, 0, end(execute)?, execute)?;
                    let mut offset = 0;
                    loop {
                        let n =
                            vfs.read(&source, offset, &mut state.work, end(execute)?, execute)?;
                        if n == 0 {
                            break;
                        }
                        write_bytes(
                            vfs,
                            &target,
                            &state.work[..n],
                            &mut offset,
                            &mut state.committed,
                            execute,
                        )?;
                    }
                    Ok(())
                })();
                if copy.as_ref().err().is_none_or(known) {
                    target.close(execute)?;
                }
                copy
            })();
            if result.as_ref().err().is_none_or(known) {
                source.close(execute)?;
            }
            result
        }
        Command::Mv => {
            let (from, name) = parent(vfs, root, cwd, args[1], execute)?;
            let result = (|| {
                let (to, new_name) = parent(vfs, root, cwd, args[2], execute)?;
                let renamed = vfs
                    .rename(&from, name, &to, new_name, end(execute)?, execute)
                    .map_err(Into::into);
                if renamed.as_ref().err().is_none_or(known) {
                    to.close(execute)?;
                }
                renamed
            })();
            if result.as_ref().err().is_none_or(known) {
                from.close(execute)?;
            }
            result
        }
        Command::Rm => {
            let (directory, name) = parent(vfs, root, cwd, args[1], execute)?;
            let result = vfs
                .unlink(&directory, name, end(execute)?, execute)
                .map_err(Into::into);
            if result.as_ref().err().is_none_or(known) {
                directory.close(execute)?;
            }
            result
        }
    }
}
/// Report only the known committed prefix; an uncertain chunk is never counted as committed.
/// Uses the independent stderr facet and original control page, not the uncertain VFS window.
pub fn report(
    command: Option<Command>,
    error: &Error,
    committed: u64,
    control: &mut [u8; 4096],
    execute: &mut Execute<'_>,
) -> Result<u32, KernelCallError> {
    let stderr = file_actions::initial_handles()[5];
    if matches!(error, Error::Usage) {
        if let Some(command) = command {
            streams::write(stderr, command.usage(), control, execute)?;
        } else {
            streams::write(
                stderr,
                b"file action: expected ls/cat/mkdir/touch/write/cp/mv/rm\r\n",
                control,
                execute,
            )?;
        }
        return Ok(2);
    }
    let message = match error {
        Error::SameFile => b"source and destination are the same file" as &[u8],
        Error::Client(workspace_client::Error::Vfs(vfs::Status::NotFound)) => b"path not found",
        Error::Client(workspace_client::Error::Vfs(vfs::Status::NotDirectory)) => {
            b"not a directory"
        }
        Error::Client(workspace_client::Error::Vfs(vfs::Status::NotFile)) => b"not a file",
        Error::Client(workspace_client::Error::Vfs(vfs::Status::Denied)) => b"permission denied",
        Error::Client(workspace_client::Error::Vfs(vfs::Status::Capacity)) => b"capacity exhausted",
        Error::Client(workspace_client::Error::Vfs(vfs::Status::Exists)) => b"already exists",
        Error::Client(workspace_client::Error::Vfs(vfs::Status::NotEmpty)) => {
            b"directory not empty"
        }
        Error::Client(workspace_client::Error::Vfs(vfs::Status::Conflict)) => b"concurrent change",
        Error::Client(workspace_client::Error::Vfs(vfs::Status::ResolutionBudget)) => {
            b"path resolution limit"
        }
        Error::Client(workspace_client::Error::Input) => b"invalid argument",
        _ => b"operation outcome unknown",
    };
    streams::write(stderr, b"file action: ", control, execute)?;
    streams::write(stderr, message, control, execute)?;
    if matches!(command, Some(Command::Write | Command::Cp)) {
        let mut digits = [0u8; 20];
        let mut n = committed;
        let mut at = digits.len();
        loop {
            at -= 1;
            digits[at] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        streams::write(stderr, b"; at least ", control, execute)?;
        streams::write(stderr, &digits[at..], control, execute)?;
        streams::write(stderr, b" bytes committed", control, execute)?;
    }
    streams::write(stderr, b"\r\n", control, execute)?;
    Ok(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{string::String, vec::Vec};
    #[repr(align(4096))]
    struct Page([u8; 4096]);
    fn h(slot: u32, kind: HandleType) -> RawHandle {
        RawHandle::new(slot, 1, kind).unwrap()
    }
    #[test]
    fn absolute_data_uses_actual_root_and_relative_uses_cwd() {
        let cwd = Directory::from_reference(h(9, HandleType::ServiceReference)).unwrap();
        let root = Directory::from_reference(h(11, HandleType::ServiceReference)).unwrap();
        let (base, path) = path_base(&cwd, &root, b"/data/docs/file").unwrap();
        assert_eq!(base.reference(), root.reference());
        assert_eq!(path, b"docs/file");
        let (base, path) = path_base(&cwd, &root, b"../file").unwrap();
        assert_eq!(base.reference(), cwd.reference());
        assert_eq!(path, b"../file");
        assert!(path_base(&cwd, &root, b"/safe/private").is_err());
    }
    struct Driver {
        page: *mut u8,
        descriptor: Vec<u8>,
        pending: Option<InvocationResultEnvelope>,
        same: bool,
        writes: usize,
        truncated: bool,
        starts: usize,
        closed: usize,
        stderr: Vec<u8>,
    }
    impl Driver {
        fn reply(
            &mut self,
            status: u32,
            words: [u64; 2],
            reference: Option<RawHandle>,
        ) -> KernelCallSuccess {
            let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
            let n = if let Some(r) = reference {
                attachments[0] = r;
                1
            } else {
                0
            };
            self.pending = Some(InvocationResultEnvelope {
                transport_status: KernelStatus::Success,
                provider_status: status,
                delivery_status: KernelStatus::Success,
                result_attachment_count: n,
                delivered_attachment_count: n,
                inline_words: words,
                attachments,
            });
            KernelCallSuccess {
                words: [h(60, HandleType::Invocation).raw(), 0, 0],
            }
        }
        fn call(&mut self, c: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
            let success = |words| Ok(KernelCallSuccess { words });
            let cap = match decode_request(c.call() as u64, c.words()).unwrap() {
                DecodedKernelRequest::WaitControl(_) => {
                    return success([0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)])
                }
                DecodedKernelRequest::CapInvoke(c) => c,
                _ => panic!("unexpected trap"),
            };
            let op = cap.control.operation();
            if cap.target == h(2, HandleType::Clock) {
                return success([100, 1, 1000]);
            }
            if cap.target == h(5, HandleType::ByteSink) {
                let n = (cap.inline_words[1] as usize).min(2);
                self.stderr.extend_from_slice(unsafe {
                    core::slice::from_raw_parts(cap.inline_words[0] as *const u8, n)
                });
                return success(ByteIoResult::bytes(n as u64, 1).to_result_words());
            }
            if cap.target == h(0, HandleType::Process) {
                self.descriptor = unsafe {
                    core::slice::from_raw_parts(
                        cap.inline_words[0] as *const u8,
                        cap.inline_words[1] as usize,
                    )
                }
                .to_vec();
                return success([h(50, HandleType::Buffer).raw(), cap.inline_words[1], 0]);
            }
            if op == META_OPERATION_CLOSE {
                if cap.target == h(60, HandleType::Invocation) {
                    self.pending.take().unwrap();
                }
                if cap.target.decode().unwrap().kind == HandleType::ServiceReference {
                    self.closed += 1;
                }
                return success([0; 3]);
            }
            if op == INVOCATION_OPERATION_TAKE_RESULT && cap.target == h(60, HandleType::Invocation)
            {
                let out = unsafe {
                    core::slice::from_raw_parts_mut(
                        cap.inline_words[0] as *mut u8,
                        cap.inline_words[1] as usize,
                    )
                };
                return success([self.pending.unwrap().encode(out).unwrap() as u64, 0, 0]);
            }
            assert_eq!(cap.target, h(6, HandleType::Endpoint));
            self.starts += 1;
            let header = InvocationDescriptorHeader::from_le_bytes(
                self.descriptor[..32].try_into().unwrap(),
            );
            assert!(header.has_valid_fixed_fields());
            let word = |i: usize| {
                u64::from_le_bytes(self.descriptor[32 + i * 8..40 + i * 8].try_into().unwrap())
            };
            let at = header.attachments_offset as usize;
            let a = HandleAttachment::from_le_bytes(
                self.descriptor[at + 40..at + 80].try_into().unwrap(),
            );
            match op {
                vfs::OPEN => {
                    assert_eq!(a.handle, h(9, HandleType::ServiceReference));
                    let path = unsafe { core::slice::from_raw_parts(self.page, word(2) as usize) };
                    let (id, slot) = if path == b"src" {
                        (1, 71)
                    } else {
                        assert_eq!(path, b"dst");
                        (if self.same { 1 } else { 2 }, 72)
                    };
                    Ok(self.reply(0, [id, 1], Some(h(slot, HandleType::ServiceReference))))
                }
                vfs::TRUNCATE => {
                    assert!(!self.same);
                    self.truncated = true;
                    Ok(self.reply(0, [0, 2], None))
                }
                vfs::READ => {
                    assert_eq!(a.handle, h(71, HandleType::ServiceReference));
                    unsafe {
                        core::ptr::copy_nonoverlapping(b"abcdef".as_ptr(), self.page, 6);
                    }
                    Ok(self.reply(0, [6, 2], None))
                }
                vfs::WRITE => {
                    assert_eq!(a.handle, h(72, HandleType::ServiceReference));
                    self.writes += 1;
                    if self.writes == 1 {
                        assert_eq!(word(3), 0);
                        Ok(self.reply(0, [2, 3], None))
                    } else {
                        assert_eq!(self.writes, 2);
                        assert_eq!(word(3), 2);
                        assert_eq!(
                            unsafe { core::slice::from_raw_parts(self.page, 4) },
                            b"cdef"
                        );
                        Ok(self.reply(vfs::Status::Capacity as u32, [0; 2], None))
                    }
                }
                _ => panic!("unexpected VFS op"),
            }
        }
    }
    #[test]
    fn ordinary_cp_uses_cwd_cap_preserves_partial_count_and_refuses_same_file_before_truncate() {
        // Actual command/Native SDK descriptors with controlled canonical service replies. Not Guest
        // authorization or Raw storage evidence; those require the later actual launch consumer.
        for same in [false, true] {
            let mut page = Page([0; 4096]);
            let mut control = Page([0; 4096]);
            let mut state = State::new();
            let mut driver = Driver {
                page: page.0.as_mut_ptr(),
                descriptor: Vec::new(),
                pending: None,
                same,
                writes: 0,
                truncated: false,
                starts: 0,
                closed: 0,
                stderr: Vec::new(),
            };
            let mut vfs = unsafe {
                VfsClient::new(
                    h(0, HandleType::Process),
                    h(2, HandleType::Clock),
                    h(6, HandleType::Endpoint),
                    h(24, HandleType::Buffer),
                    page.0.as_mut_ptr(),
                    RawHandle::INVALID,
                )
            }
            .unwrap();
            let cwd = Directory::from_reference(h(9, HandleType::ServiceReference)).unwrap();
            let root = Directory::from_reference(h(11, HandleType::ServiceReference)).unwrap();
            let mut execute = |c| driver.call(c);
            let error = command_run(
                &mut state,
                Command::Cp,
                &["cp", "src", "dst"],
                &mut vfs,
                &root,
                &cwd,
                &mut control.0,
                &mut execute,
            )
            .unwrap_err();
            assert_eq!(state.committed, if same { 0 } else { 2 });
            assert_eq!(
                error,
                if same {
                    Error::SameFile
                } else {
                    Error::Client(workspace_client::Error::Vfs(vfs::Status::Capacity))
                }
            );
            assert_eq!(
                report(
                    Some(Command::Cp),
                    &error,
                    state.committed,
                    &mut control.0,
                    &mut execute
                )
                .unwrap(),
                1
            );
            drop(execute);
            assert_eq!(driver.closed, 2);
            assert_eq!(driver.truncated, !same);
            assert_eq!(driver.starts, if same { 2 } else { 6 });
            let stderr = String::from_utf8(driver.stderr).unwrap();
            assert!(stderr.contains(if same {
                "at least 0 bytes committed"
            } else {
                "at least 2 bytes committed"
            }));
        }
        // The command has no Env grant. Its sparse table keeps MM8/cwd9 with seven extras.
        let slots = file_actions::entry_slots();
        assert_eq!(slots.len(), 9);
        let extras: Vec<_> = slots[2..]
            .iter()
            .map(|slot| {
                shared::namespace::InitialHandleSpec::new(
                    slot.target_slot,
                    slot.kind,
                    if slot.kind == HandleType::Clock {
                        CLOCK_RIGHT_READ_NOW
                    } else {
                        1
                    },
                )
                .unwrap()
            })
            .collect();
        let plan = shared::namespace::CoreInitialPlan::new(
            file_actions::ENTRY_ID,
            0,
            1,
            AbsoluteDeadline::new(1000, 1),
        )
        .unwrap()
        .with_initial_handles(&extras)
        .unwrap();
        assert_eq!(plan.initial_handle_count(), 9);
        assert_eq!(plan.moved_extra_count(), 6);
        assert_eq!(
            shared::namespace::CoreInitialPlan::from_words(&plan.words()).unwrap(),
            plan
        );
        let moved: Vec<_> = extras
            .iter()
            .filter(|e| e.kind != HandleType::Clock)
            .map(|e| h(e.slot + 30, e.kind))
            .collect();
        let (bytes, _) = shared::namespace::encode_stage_initial_move_descriptor(
            h(80, HandleType::Namespace),
            &moved,
            plan,
        )
        .unwrap();
        assert!(
            InvocationDescriptorHeader::from_le_bytes(bytes[..32].try_into().unwrap())
                .has_valid_fixed_fields()
        );
    }
}
