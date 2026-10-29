//! Ordinary shell input and command dispatch over the published standard streams.
use crate::{
    boot_invocation as io,
    shell_syntax::{self, Token, TokenKind},
    workspace_client::{self, Directory, EnvironmentClient, EnvironmentSession, VfsClient},
};
use runtime_native::trap::{
    ControlBufferSnapshot, InvocationStartResult, KernelCallError, KernelCallSuccess, TrapCall,
    WaitManyResult,
};
use shared::{byte_stream::*, environment_service::Map, kernel_abi::*, namespace::*, shell_entry};

pub struct State {
    line: [u8; shared::startup_abi::STARTUP_ARG_MAX_BYTES],
    expanded: [u8; shared::startup_abi::STARTUP_ARG_MAX_BYTES],
    tokens: [Token; shared::startup_abi::STARTUP_ARG_MAX_COUNT],
    length: usize,
    discard: bool,
    skip_lf: bool,
    environment: Map,
    environment_block: [u8; 4096],
    cwd_path: [u8; shared::vfs_service::PATH_MAX],
    cwd_length: usize,
    next_path: [u8; shared::vfs_service::PATH_MAX],
    action_body: [u8; 4096],
    action_key: u64,
    last_status: u64,
    action: crate::shell_action::State,
}
impl State {
    pub const fn new() -> Self {
        Self {
            line: [0; shared::startup_abi::STARTUP_ARG_MAX_BYTES],
            expanded: [0; shared::startup_abi::STARTUP_ARG_MAX_BYTES],
            tokens: [Token {
                kind: TokenKind::Word,
                start: 0,
                len: 0,
            }; shared::startup_abi::STARTUP_ARG_MAX_COUNT],
            length: 0,
            discard: false,
            skip_lf: false,
            environment: Map::new(),
            environment_block: [0; 4096],
            cwd_path: [0; shared::vfs_service::PATH_MAX],
            cwd_length: 0,
            next_path: [0; shared::vfs_service::PATH_MAX],
            action_body: [0; 4096],
            action_key: 0,
            last_status: 0,
            action: crate::shell_action::State::new(),
        }
    }
}

type Execute<'a> = dyn FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError> + 'a;

fn end(execute: &mut Execute<'_>) -> Result<AbsoluteDeadline, KernelCallError> {
    io::deadline(
        shell_entry::initial_handles()[2],
        shared::system_boot::ASSEMBLER_CALL_DEADLINE_TICKS,
        &mut |c| execute(c),
    )
}
fn close(b: ControlBufferSnapshot, execute: &mut Execute<'_>) -> Result<(), KernelCallError> {
    execute(TrapCall::close_control_buffer(b.handle()).map_err(KernelCallError::Kernel)?)
        .and_then(KernelCallSuccess::expect_empty)
}
fn snapshot(
    bytes: &[u8],
    page: &mut [u8; 4096],
    end: AbsoluteDeadline,
    execute: &mut Execute<'_>,
) -> Result<ControlBufferSnapshot, KernelCallError> {
    io::snapshot_public_descriptor(
        shell_entry::initial_handles()[0],
        bytes,
        page,
        end,
        &mut |c| execute(c),
    )
}
pub(crate) fn wait(
    handle: RawHandle,
    sequence: u64,
    interests: u32,
    page: &mut [u8; 4096],
    execute: &mut Execute<'_>,
) -> Result<(), KernelCallError> {
    let deadline = end(execute)?;
    let spec = WaitSpec {
        target: handle,
        expected: sequence,
        interests,
        flags: 0,
        user_key: 0,
    };
    let b = snapshot(&spec.to_le_bytes(), page, deadline, execute)?;
    let waited =
        execute(TrapCall::wait_many(b.handle(), 1, deadline).map_err(KernelCallError::Kernel)?)
            .and_then(|r| WaitManyResult::from_call_success(r, 1));
    close(b, execute)?;
    match waited {
        Ok(_) | Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)) => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod data_root_path_tests {
    use super::path;

    #[test]
    fn absolute_data_and_relative_cwd_resolve_to_the_same_user_root() {
        let mut out = [0; shared::vfs_service::PATH_MAX];
        let len = path(b"/data/work", b"../notes", &mut out).unwrap();
        assert_eq!(&out[..len], b"/data/notes");
        let len = path(b"/data/work", b"/data/notes", &mut out).unwrap();
        assert_eq!(&out[..len], b"/data/notes");
        let len = path(b"/data/work", b"/data", &mut out).unwrap();
        assert_eq!(&out[..len], b"/data");
        assert_eq!(
            crate::workspace_client::VfsClient::user_data_relative(&out[..len]),
            Some(&b"."[..])
        );
    }
}
pub(crate) fn write(
    handle: RawHandle,
    mut bytes: &[u8],
    page: &mut [u8; 4096],
    execute: &mut Execute<'_>,
) -> Result<(), KernelCallError> {
    while !bytes.is_empty() {
        let r = execute(
            TrapCall::byte_sink_write(handle, bytes.as_ptr() as u64, bytes.len() as u64)
                .map_err(KernelCallError::Kernel)?,
        )?;
        let r = ByteIoResult::from_write_words(r.words, bytes.len() as u64)
            .ok_or(KernelCallError::NonCanonicalSuccess)?;
        match r.kind {
            ByteIoOutcomeKind::Bytes if r.count != 0 => bytes = &bytes[r.count as usize..],
            ByteIoOutcomeKind::WouldBlock => wait(
                handle,
                r.readiness_sequence,
                BYTE_SINK_BROKEN,
                page,
                execute,
            )?,
            ByteIoOutcomeKind::BrokenStream => {
                return Err(KernelCallError::Kernel(KernelStatus::ProviderDead))
            }
            _ => return Err(KernelCallError::NonCanonicalSuccess),
        }
    }
    Ok(())
}
pub(crate) fn ready(page:&mut[u8;4096],execute:&mut Execute<'_>)->Result<(),KernelCallError>{
    let h = shell_entry::initial_handles();
    io::report_node_ready_with(
        h[0],
        h[1],
        h[2],
        shared::system_boot::ASSEMBLER_CALL_DEADLINE_TICKS,
        page,
        &mut |call| execute(call),
    )
}
pub(crate) fn ready_observation(page: &mut [u8; 4096], execute: &mut Execute<'_>) -> Result<ReportNodeReadyReply, KernelCallError> {
    let h = shell_entry::initial_handles();
    let deadline = io::namespace_deadline(h[1], &mut |call| execute(call))?;
    let request = ReportNodeReadyRequest::new(h[1], deadline).unwrap();
    let b = snapshot(&request.encode_descriptor(), page, deadline, execute)?;
    let started = execute(
        TrapCall::namespace_report_node_ready_start(h[1], request, b.handle())
            .map_err(KernelCallError::Kernel)?,
    )
    .and_then(InvocationStartResult::from_call_success);
    close(b, execute)?;
    let invocation = started?.invocation();
    let result = io::take_terminal(
        invocation,
        deadline,
        h[2],
        shared::system_boot::ASSEMBLER_CALL_DEADLINE_TICKS,
        &mut |c| execute(c),
    );
    execute(TrapCall::close_invocation(invocation).map_err(KernelCallError::Kernel)?)
        .and_then(KernelCallSuccess::expect_empty)?;
    let reply=ReportNodeReadyReply::decode(&result?).map_err(|_|KernelCallError::NonCanonicalSuccess)?;
    if reply.status()!=NamespaceStatus::Ok {
        return Err(KernelCallError::Kernel(KernelStatus::WrongState));
    }
    Ok(reply)
}

/// Build only a logical display path. Lookup uses the uncollapsed request and actual cwd
/// capability, so a symlink or regular file is resolved before a following dot-dot.
fn path(current: &[u8], requested: &[u8], out: &mut [u8]) -> Result<usize, ()> {
    if out.len() < b"/data".len() || requested.contains(&0) {
        return Err(());
    }
    out[..5].copy_from_slice(b"/data");
    let mut len = 5;
    let absolute = requested.starts_with(b"/");
    let requested = if requested == b"/data" {
        &[][..]
    } else if let Some(relative) = requested.strip_prefix(b"/data/") {
        relative
    } else {
        if requested.starts_with(b"/") {
            return Err(());
        }
        requested
    };
    let current = if absolute {
        &[][..]
    } else {
        current.strip_prefix(b"/data/").unwrap_or(&[])
    };
    for bytes in [current, requested] {
        for part in bytes.split(|b| *b == b'/').filter(|p| !p.is_empty()) {
            if part == b"." {
                continue;
            }
            if part == b".." {
                while len > 5 && out[len - 1] != b'/' {
                    len -= 1;
                }
                if len > 5 {
                    len -= 1;
                }
                continue;
            }
            let separator = 1;
            let next = len
                .checked_add(separator)
                .and_then(|n| n.checked_add(part.len()))
                .ok_or(())?;
            if next > out.len() {
                return Err(());
            }
            if separator != 0 {
                out[len] = b'/';
                len += 1;
            }
            out[len..next].copy_from_slice(part);
            len = next;
        }
    }
    Ok(len)
}
fn refresh_environment(
    client: &mut EnvironmentClient,
    session:&mut EnvironmentSession,
    map: &mut Map,
    block: &mut [u8; 4096],
    execute: &mut Execute<'_>,
) -> Result<(), workspace_client::Error> {
    let deadline = end(execute)?;
    *map = client.refresh_session(session,block,deadline,execute)?;
    Ok(())
}
fn client_failure(
    error: workspace_client::Error,
    page: &mut [u8; 4096],
    execute: &mut Execute<'_>,
) -> Result<(), KernelCallError> {
    use shared::{environment_service::Status as Env, vfs_service::Status as Vfs};
    use workspace_client::Error;
    let message = match error {
        Error::Kernel(e) => return Err(e),
        Error::Protocol => return Err(KernelCallError::NonCanonicalSuccess),
        Error::Input => b"shell: invalid argument\r\n" as &[u8],
        Error::Vfs(Vfs::NotFound) => b"shell: no such directory\r\n",
        Error::Vfs(Vfs::NotDirectory) => b"shell: not a directory\r\n",
        Error::Vfs(Vfs::Denied) | Error::Environment(Env::Denied) => {
            b"shell: permission denied\r\n"
        }
        Error::Environment(Env::Conflict) | Error::Vfs(Vfs::Conflict) => {
            b"shell: concurrent change\r\n"
        }
        Error::Environment(Env::Capacity) | Error::Vfs(Vfs::Capacity) => {
            b"shell: capacity exhausted\r\n"
        }
        Error::Vfs(Vfs::ResolutionBudget) => b"shell: path resolution limit\r\n",
        Error::Environment(Env::Unavailable) | Error::Vfs(Vfs::Unavailable) => {
            b"shell: service unavailable\r\n"
        }
        _ => b"shell: invalid argument\r\n",
    };
    write(shell_entry::initial_handles()[5], message, page, execute)
}
fn initialization_error(error: workspace_client::Error) -> KernelCallError {
    match error {
        workspace_client::Error::Kernel(e) => e,
        workspace_client::Error::Protocol => KernelCallError::NonCanonicalSuccess,
        _ => KernelCallError::Kernel(KernelStatus::WrongState),
    }
}

/// Acquire the original two endpoint-bound MM windows and prepare real cwd/session state before
/// Ready. A normal exit logs out, closes both actual Directory refs and the returned windows.
/// Unknown transport/custody failures return to the original process-exit owner without replay.
/// # Safety
/// Each page is its distinct linker-approved aligned Ordinary RW window, not aliased by Rust
/// references or other consumers while an IPC owns custody.
pub unsafe fn run(
    state: &mut State,
    vfs_page: *mut u8,
    environment_page: *mut u8,
    page: &mut [u8; 4096],
    execute: &mut Execute<'_>,
) -> Result<(), KernelCallError> {
    let h = shell_entry::initial_handles();
    let profile = |key| BulkBufferProfileKey::new(key).ok_or(KernelCallError::NonCanonicalSuccess);
    let vfs_buffer =
        workspace_client::acquire_window(h[2], h[8], 1, profile(1)?, vfs_page, execute)?;
    let env_buffer =
        workspace_client::acquire_window(h[2], h[8], 2, profile(2)?, environment_page, execute)?;
    let mut vfs =
        unsafe { VfsClient::new(h[0], h[2], h[6], vfs_buffer, vfs_page, RawHandle::INVALID) }
            .map_err(initialization_error)?;
    let mut environment = unsafe {
        EnvironmentClient::new(
            h[0],
            h[2],
            h[7],
            env_buffer,
            environment_page,
            RawHandle::INVALID,
        )
    }
    .map_err(initialization_error)?;
    let mut session = environment
        .open(end(execute)?, execute)
        .map_err(initialization_error)?;
    refresh_environment(
        &mut environment,
        &mut session,
        &mut state.environment,
        &mut state.environment_block,
        execute,
    )
    .map_err(initialization_error)?;
    let root = vfs
        .user_data_root(shared::vfs_service::ALL_RIGHTS, end(execute)?, execute)
        .map_err(initialization_error)?;
    let mut cwd = vfs
        .open_directory(
            &root,
            b".",
            shared::vfs_service::ALL_RIGHTS,
            end(execute)?,
            execute,
        )
        .map_err(initialization_error)?;
    state.cwd_path[..5].copy_from_slice(b"/data");
    state.cwd_length = 5;
    ready(page, execute)?;
    write(h[4], b"ScriptOS shell\r\n$ ", page, execute)?;
    run_commands(
        state,
        &root,
        &mut cwd,
        &mut vfs,
        &mut environment,
        &mut session,
        page,
        execute,
    )?;
    let logout = environment.logout(&mut session, end(execute)?, execute);
    if let Err(workspace_client::Error::Kernel(e)) = &logout {
        return Err(*e);
    }
    if matches!(logout, Err(workspace_client::Error::Protocol)) {
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    session.close(execute)?;
    cwd.close(execute)?;
    root.close(execute)?;
    for buffer in [vfs_buffer, env_buffer] {
        execute(TrapCall::close_control_buffer(buffer).map_err(KernelCallError::Kernel)?)
            .and_then(KernelCallSuccess::expect_empty)?;
    }
    logout.map_err(initialization_error)
}

fn run_commands(
    state: &mut State,
    root: &Directory,
    cwd: &mut Directory,
    vfs: &mut VfsClient,
    environment: &mut EnvironmentClient,
    session: &mut EnvironmentSession,
    page: &mut [u8; 4096],
    execute: &mut Execute<'_>,
) -> Result<(), KernelCallError> {
    let h = shell_entry::initial_handles();
    loop {
        let mut byte = [0];
        let r = execute(
            TrapCall::byte_source_read(h[3], byte.as_mut_ptr() as u64, 1)
                .map_err(KernelCallError::Kernel)?,
        )?;
        let r = ByteIoResult::from_read_words(r.words, 1)
            .ok_or(KernelCallError::NonCanonicalSuccess)?;
        match r.kind {
            ByteIoOutcomeKind::WouldBlock => {
                wait(
                    h[3],
                    r.readiness_sequence,
                    BYTE_SOURCE_READABLE | BYTE_SOURCE_EOF,
                    page,
                    execute,
                )?;
                continue;
            }
            ByteIoOutcomeKind::EndOfFile => return Ok(()),
            ByteIoOutcomeKind::Bytes if r.count == 1 => {}
            _ => return Err(KernelCallError::NonCanonicalSuccess),
        }
        let b = byte[0];
        if b == 3 {
            state.line.fill(0);
            state.expanded.fill(0);
            state.length = 0;
            state.discard = false;
            state.skip_lf = false;
            write(h[4], b"^C\r\n$ ", page, execute)?;
            continue;
        }
        if state.skip_lf && b == b'\n' {
            state.skip_lf = false;
            continue;
        }
        state.skip_lf = b == b'\r';
        if matches!(b, b'\r' | b'\n') {
            let mut exit = false;
            if state.discard {
                state.last_status = 1;
                write(h[5], b"shell: line too long\r\n", page, execute)?;
            } else if state.length != 0 {
                let mut digits = [0; 20];
                let mut at = digits.len();
                let mut value = state.last_status;
                loop {
                    at -= 1;
                    digits[at] = b'0' + (value % 10) as u8;
                    value /= 10;
                    if value == 0 { break; }
                }
                let status = core::str::from_utf8(&digits[at..]).unwrap();
                let parsed = core::str::from_utf8(&state.line[..state.length])
                    .ok()
                    .and_then(|line| {
                        shell_syntax::parse(
                            line,
                            |key| {
                                if key == "?" {
                                    return Some(status);
                                }
                                state
                                    .environment
                                    .entries()
                                    .find(|e| e.key == key)
                                    .and_then(|e| e.value)
                            },
                            &mut state.expanded,
                            &mut state.tokens,
                        )
                        .ok()
                    });
                match parsed {
                    Some(p) => {
                        state.last_status = 0;
                        let first = p.tokens[0];
                        let command = &p.bytes[first.start..first.start + first.len];
                        let simple = p.tokens.iter().all(|t| t.kind == TokenKind::Word);
                        if command == b"exit" && simple && p.tokens.len() == 1 {
                            exit = true;
                        } else if command == b"help" && simple && p.tokens.len() == 1 {
                            write(h[4],b"cd [PATH]             change directory\r\nexport NAME=VALUE     set session environment\r\nhelp                  show available commands\r\nexit                  close this shell\r\n",page,execute)?;
                        } else if command == b"cd" {
                            if !simple || p.tokens.len() > 2 {
                                state.last_status = 1;
                                write(h[5], b"shell: usage: cd [PATH]\r\n", page, execute)?;
                            } else {
                                let requested = if p.tokens.len() == 2 {
                                    let t = p.tokens[1];
                                    &p.bytes[t.start..t.start + t.len]
                                } else {
                                    state
                                        .environment
                                        .entries()
                                        .find(|e| e.key == "HOME")
                                        .and_then(|e| e.value)
                                        .unwrap_or("/")
                                        .as_bytes()
                                };
                                match path(
                                    &state.cwd_path[..state.cwd_length],
                                    requested,
                                    &mut state.next_path,
                                ) {
                                    Err(()) => {
                                        state.last_status = 1;
                                        if requested.starts_with(b"/")
                                            && workspace_client::VfsClient::user_data_relative(requested)
                                                .is_none()
                                        {
                                            client_failure(
                                                workspace_client::Error::Vfs(
                                                    shared::vfs_service::Status::NotFound,
                                                ),
                                                page,
                                                execute,
                                            )?;
                                        } else {
                                            write(h[5], b"shell: path too long\r\n", page, execute)?;
                                        }
                                    }
                                    Ok(len) => {
                                        let (base, lookup) =
                                            workspace_client::VfsClient::user_data_relative(requested)
                                                .map(|path| (&*root, path))
                                                .unwrap_or((&*cwd, requested));
                                        match vfs.open_directory(
                                            base,
                                            lookup,
                                            shared::vfs_service::ALL_RIGHTS,
                                            end(execute)?,
                                            execute,
                                        ) {
                                            Ok(directory) => {
                                                let old = core::mem::replace(cwd, directory);
                                                old.close(execute)?;
                                                state.cwd_path[..len]
                                                    .copy_from_slice(&state.next_path[..len]);
                                                state.cwd_path[len..].fill(0);
                                                state.cwd_length = len;
                                            }
                                            Err(e) => {
                                                state.last_status = 1;
                                                client_failure(e, page, execute)?;
                                            }
                                        }
                                    }
                                }
                            }
                        } else if command == b"export" {
                            if !simple || p.tokens.len() != 2 {
                                state.last_status = 1;
                                write(h[5], b"shell: usage: export NAME=VALUE\r\n", page, execute)?;
                            } else {
                                let t = p.tokens[1];
                                let assignment = &p.bytes[t.start..t.start + t.len];
                                let split = assignment.iter().position(|b| *b == b'=');
                                let pair = split.and_then(|i| {
                                    Some((
                                        core::str::from_utf8(&assignment[..i]).ok()?,
                                        core::str::from_utf8(&assignment[i + 1..]).ok()?,
                                    ))
                                });
                                if let Some((key, value)) = pair {
                                    match environment.set(
                                        session,
                                        key,
                                        value,
                                        end(execute)?,
                                        execute,
                                    ) {
                                        Ok(()) => {
                                            refresh_environment(
                                                environment,
                                                session,
                                                &mut state.environment,
                                                &mut state.environment_block,
                                                execute,
                                            )
                                            .map_err(initialization_error)?;
                                        }
                                        Err(e) => {
                                            state.last_status = 1;
                                            client_failure(e, page, execute)?;
                                        }
                                    }
                                } else {
                                    state.last_status = 1;
                                    write(
                                        h[5],
                                        b"shell: usage: export NAME=VALUE\r\n",
                                        page,
                                        execute,
                                    )?;
                                }
                            }
                        } else {
                            state.last_status = crate::shell_action::run(&mut state.action, p.bytes, p.tokens, root, cwd, vfs, Some((&mut *environment, &*session)),
                                &mut state.action_key, &mut state.skip_lf, &mut state.action_body,
                                page, execute)?;
                            if state.action.uses_environment(){refresh_environment(environment,session,&mut state.environment,
                                &mut state.environment_block,execute).map_err(initialization_error)?;}
                        }
                    }
                    None => {
                        state.last_status = 1;
                        write(h[5], b"shell: invalid command syntax\r\n", page, execute)?;
                    }
                }
            }
            state.line.fill(0);
            state.expanded.fill(0);
            state.length = 0;
            state.discard = false;
            if exit {
                return Ok(());
            }
            write(h[4], b"$ ", page, execute)?;
        } else if matches!(b, 8 | 127) && !state.discard {
            if state.length != 0 {
                state.length -= 1;
                while state.length > 0 && state.line[state.length] & 0xc0 == 0x80 {
                    state.length -= 1;
                }
                state.line[state.length..].fill(0);
            }
        } else if state.length < state.line.len() && !state.discard {
            state.line[state.length] = b;
            state.length += 1;
        } else {
            state.discard = true;
            state.line.fill(0);
            state.length = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{string::String, vec::Vec};
    use shared::{caller_user_scope::UserScope, environment_service as env, vfs_service as vfs};
    #[repr(align(4096))]
    struct Page([u8; 4096]);
    fn h(slot: u32, kind: HandleType) -> RawHandle {
        RawHandle::new(slot, 1, kind).unwrap()
    }
    struct Driver {
        descriptor: Vec<u8>,
        pending: Option<InvocationResultEnvelope>,
        input: &'static [u8],
        at: usize,
        output: Vec<u8>,
        errors: Vec<u8>,
        vfs_page: *mut u8,
        env_page: *mut u8,
        map: Map,
        view: Option<env::View>,
        block: [u8; 4096],
        session: u64,
        views: u64,
        mm: Vec<u64>,
        opened: usize,
        closed: Vec<RawHandle>,
        logout: bool,
        ready: bool,
    }
    impl Driver {
        fn reply(&mut self, words: [u64; 2], reference: Option<RawHandle>) -> KernelCallSuccess {
            let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
            let n = if let Some(r) = reference {
                attachments[0] = r;
                1
            } else {
                0
            };
            assert!(self.pending.is_none());
            self.pending = Some(InvocationResultEnvelope {
                transport_status: KernelStatus::Success,
                provider_status: 0,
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
            if cap.target == h(3, HandleType::ByteSource) {
                assert!(self.ready);
                if self.at == self.input.len() {
                    return success(ByteIoResult::end_of_file(1).to_result_words());
                }
                unsafe {
                    *(cap.inline_words[0] as *mut u8) = self.input[self.at];
                }
                self.at += 1;
                return success(ByteIoResult::bytes(1, 1).to_result_words());
            }
            if cap.target == h(4, HandleType::ByteSink) || cap.target == h(5, HandleType::ByteSink)
            {
                let bytes = unsafe {
                    core::slice::from_raw_parts(
                        cap.inline_words[0] as *const u8,
                        cap.inline_words[1] as usize,
                    )
                };
                if cap.target == h(4, HandleType::ByteSink) {
                    self.output.extend_from_slice(bytes);
                } else {
                    self.errors.extend_from_slice(bytes);
                }
                return success(ByteIoResult::bytes(bytes.len() as u64, 1).to_result_words());
            }
            if cap.target == h(0, HandleType::Process) {
                assert_eq!(op, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER);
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
                    assert!(self.pending.take().is_some());
                } else {
                    self.closed.push(cap.target);
                }
                return success([0; 3]);
            }
            if op == INVOCATION_OPERATION_TAKE_RESULT && cap.target == h(60, HandleType::Invocation)
            {
                let e = self.pending.unwrap();
                let out = unsafe {
                    core::slice::from_raw_parts_mut(
                        cap.inline_words[0] as *mut u8,
                        cap.inline_words[1] as usize,
                    )
                };
                return success([e.encode(out).unwrap() as u64, 0, 0]);
            }
            if op == SERVICE_REFERENCE_OPERATION_RESOLVE_ENVIRONMENT_VIEW
                && cap
                    .target
                    .decode()
                    .is_some_and(|p| p.kind == HandleType::ServiceReference)
            {
                let view = self.view.unwrap();
                assert_eq!(
                    cap.target,
                    h(200 + self.views as u32, HandleType::ServiceReference)
                );
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        view.words().as_ptr(),
                        cap.inline_words[1] as *mut u64,
                        10,
                    );
                }
                return success([
                    view.revision,
                    SERVICE_REFERENCE_FACT_BYTES as u64,
                    view.scope.expires,
                ]);
            }
            if cap.target == h(1, HandleType::Namespace) && op == DESCRIBE_GRANT {
                assert_eq!(cap.control.mode(), InvokeMode::Blocking);
                return success([900, 1, 120]);
            }
            assert_eq!(cap.control.mode(), InvokeMode::Start);
            if cap.target == h(8, HandleType::Endpoint) {
                assert_eq!(cap.inline_words[0], self.mm.len() as u64 + 1);
                assert_eq!(cap.inline_words[1], cap.inline_words[0]);
                self.mm.push(cap.inline_words[0]);
                let (page, slot) = if self.mm.len() == 1 {
                    (self.vfs_page, 24)
                } else {
                    (self.env_page, 25)
                };
                return Ok(self.reply([page as u64, 4096], Some(h(slot, HandleType::Buffer))));
            }
            if cap.target == h(1, HandleType::Namespace) {
                assert_eq!(cap.deadline, AbsoluteDeadline::new(120, 1));
                assert_eq!(self.opened, 1);
                assert_eq!(self.views, 1);
                self.ready = true;
                return Ok(self.reply([1, 1], None));
            }
            let header = InvocationDescriptorHeader::from_le_bytes(
                self.descriptor[..32].try_into().unwrap(),
            );
            assert!(header.has_valid_fixed_fields());
            let word = |i: usize| {
                u64::from_le_bytes(self.descriptor[32 + i * 8..40 + i * 8].try_into().unwrap())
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
            if cap.target == h(6, HandleType::Endpoint) {
                assert_eq!(word(0), 0);
                assert_eq!(attachment(0).handle, h(24, HandleType::Buffer));
                if op == vfs::ROOT {
                    return Ok(self.reply([1, 0], Some(h(100, HandleType::ServiceReference))));
                }
                assert_eq!(op, vfs::OPEN);
                assert_eq!(
                    attachment(1).handle,
                    h(100 + self.opened as u32, HandleType::ServiceReference)
                );
                let path = unsafe { core::slice::from_raw_parts(self.vfs_page, word(2) as usize) };
                let expected = [&b"."[..], &b"from-view"[..], &b".."[..], &b"link/.."[..]]
                    [self.opened];
                assert_eq!(path, expected);
                self.opened += 1;
                let file = if self.opened == 2 { 1 } else { 0 };
                return Ok(self.reply(
                    [file, 2],
                    Some(h(100 + self.opened as u32, HandleType::ServiceReference)),
                ));
            }
            assert_eq!(cap.target, h(7, HandleType::Endpoint));
            assert_eq!(attachment(0).handle, h(25, HandleType::Buffer));
            assert_eq!(word(4), 0);
            match op {
                env::OPEN_SESSION=>{self.session=1;Ok(self.reply([0,1],Some(h(150,HandleType::ServiceReference))))},
                env::SESSION => match word(0) {
                    2 => {
                        assert_eq!(word(3), 1);
                        let map = Map::parse(
                            unsafe { core::slice::from_raw_parts(self.env_page, word(2) as usize) },
                            false,
                        )
                        .unwrap();
                        let e = map.entries().next().unwrap();
                        assert_eq!((e.key, e.value), ("FOO", Some("bar")));
                        // A different actual view proves expansion reads the returned view rather
                        // than a local export mirror (a concurrent writer could make this change).
                        self.map = Map::empty().set("FOO", Some("from-view")).unwrap();
                        self.session = 2;
                        Ok(self.reply([0, 2], None))
                    }
                    5 => {
                        assert_eq!(word(3), 2);
                        self.logout = true;
                        Ok(self.reply([0, 0], None))
                    }
                    _ => panic!("unexpected session action"),
                },
                env::CREATE_VIEW => {
                    self.views += 1;
                    let mut view = env::View {
                        scope: UserScope {
                            user: 7,
                            workspace: 2,
                            generation: 1,
                            clock_epoch: 1,
                            expires: 100_000_000,
                        },
                        base: 0,
                        revision: self.views,
                        object: [1; 32],
                        bytes: env::BLOCK_HEADER + self.map.bytes().len(),
                    };
                    let n =
                        env::encode_block(view, self.session, &self.map, &mut self.block).unwrap();
                    view.object = shared::raw_store::raw_store_object_id(&self.block[..n]);
                    self.view = Some(view);
                    Ok(self.reply(
                        [view.revision, n as u64],
                        Some(h(200 + self.views as u32, HandleType::ServiceReference)),
                    ))
                }
                env::READ_VIEW => {
                    assert_eq!(
                        attachment(1).handle,
                        h(200 + self.views as u32, HandleType::ServiceReference)
                    );
                    let view = self.view.unwrap();
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            self.block.as_ptr(),
                            self.env_page,
                            view.bytes,
                        );
                    }
                    Ok(self.reply([view.bytes as u64, view.revision], None))
                }
                _ => panic!("unexpected service"),
            }
        }
    }
    #[test]
    fn actual_shell_builtin_clients_refresh_view_switch_cwd_interrupt_and_close() {
        // Actual Shell, shared descriptors and Native SDK calls; canonical Host terminal replies
        // are controlled. This does not claim Guest authorization, real provider or disk evidence.
        let mut vp = Page([0; 4096]);
        let mut ep = Page([0; 4096]);
        let mut control = Page([0; 4096]);
        let mut driver = Driver {
            descriptor: Vec::new(),
            pending: None,
            input: b"discard\x03export FOO=bar\ncd $FOO\ncd ..\ncd link/..\nhelp\nexit\n",
            at: 0,
            output: Vec::new(),
            errors: Vec::new(),
            vfs_page: vp.0.as_mut_ptr(),
            env_page: ep.0.as_mut_ptr(),
            map: Map::empty(),
            view: None,
            block: [0; 4096],
            session: 0,
            views: 0,
            mm: Vec::new(),
            opened: 0,
            closed: Vec::new(),
            logout: false,
            ready: false,
        };
        let mut state = State::new();
        unsafe {
            run(
                &mut state,
                vp.0.as_mut_ptr(),
                ep.0.as_mut_ptr(),
                &mut control.0,
                &mut |c| driver.call(c),
            )
        }
        .unwrap();
        assert_eq!(driver.mm, [1, 2]);
        assert_eq!((driver.views, driver.opened), (2, 4));
        assert!(driver.logout);
        assert!(driver.errors.is_empty());
        let output = String::from_utf8(driver.output).unwrap();
        assert!(output.contains("^C\r\n$ "));
        assert!(output.contains("cd [PATH]"));
        assert!(!output.contains("action unavailable"));
        assert_eq!(&state.cwd_path[..state.cwd_length], b"/data");
        assert_eq!(
            state.environment.entries().next().unwrap().value,
            Some("from-view")
        );
        assert!(state.line.iter().chain(&state.expanded).all(|b| *b == 0));
        for r in [
            h(24, HandleType::Buffer),
            h(25, HandleType::Buffer),
            h(100, HandleType::ServiceReference),
            h(101, HandleType::ServiceReference),
            h(102, HandleType::ServiceReference),
            h(103, HandleType::ServiceReference),
            h(104, HandleType::ServiceReference),
            h(150, HandleType::ServiceReference),
            h(201, HandleType::ServiceReference),
            h(202, HandleType::ServiceReference),
        ] {
            assert_eq!(driver.closed.iter().filter(|h| **h == r).count(), 1);
        }
    }
}
