//! Foreground Actions use the original Namespace launch records and actual ByteChannels.
//! Intermediate pipe ends Move directly into adjacent children; Shell pumps only external I/O.
use crate::{
    boot_invocation as io,
    namespace_user_client::{self, Client, Error as ActionError},
    shell_runtime::write,
    shell_syntax::{Token, TokenKind},
    workspace_client::{self, Directory, File, Node, VfsClient},
};
use runtime_native::trap::{
    BootMonotonicInstant, ByteChannelCreateSuccess, KernelCallError, TrapCall, WaitManyResult,
};
use shared::{
    byte_stream::*,
    kernel_abi::*,
    namespace::{
        user_actions::{LaunchBody, Receipt},
        NamespaceStatus,
    },
    native_action::{NativeTargetReference, TARGET_BYTES},
    shell_entry, vfs_service as vfs,
};
type Execute<'a> = namespace_user_client::Execute<'a>;
const STAGES: usize = (shared::startup_abi::STARTUP_ARG_MAX_COUNT + 1) / 2;
#[derive(Clone, Copy)]
struct Stage {
    start: usize,
    end: usize,
    target: [u8; TARGET_BYTES],
    stdio: [RawHandle; 4],
    peers: [RawHandle; 3],
    input: RawHandle,
    output: RawHandle,
    append: bool,
    read_at: u64,
    written: u64,
    receipt: Option<Receipt>,
    status: Option<u64>,
    eof: [bool; 2],
}
impl Stage {
    const EMPTY: Self = Self {
        start: 0,
        end: 0,
        target: [0; TARGET_BYTES],
        stdio: [RawHandle::INVALID; 4],
        peers: [RawHandle::INVALID; 3],
        input: RawHandle::INVALID,
        output: RawHandle::INVALID,
        append: false,
        read_at: 0,
        written: 0,
        receipt: None,
        status: None,
        eof: [false; 2],
    };
}
/// Fixed scratch owned by the existing Shell, bounded only by the original parser capacity.
pub struct State {
    stages: [Stage; STAGES],
    count: usize,
    pending: [u8; 256],
    owner: usize,
    offset: usize,
    length: usize,
}
impl State {
    pub const fn new() -> Self {
        Self {
            stages: [Stage::EMPTY; STAGES],
            count: 0,
            pending: [0; 256],
            owner: 0,
            offset: 0,
            length: 0,
        }
    }
    pub fn uses_environment(&self)->bool {self.stages[..self.count].iter().any(|stage|
        NativeTargetReference::parse(&stage.target).is_ok_and(|target|target.action.name=="env"))}

}
#[derive(Debug)]
enum Failure {
    Kernel(KernelCallError),
    Client(workspace_client::Error),
    Action(ActionError),
    Arguments,
}
impl From<KernelCallError> for Failure {
    fn from(e: KernelCallError) -> Self {
        Self::Kernel(e)
    }
}
impl From<workspace_client::Error> for Failure {
    fn from(e: workspace_client::Error) -> Self {
        Self::Client(e)
    }
}
impl From<ActionError> for Failure {
    fn from(e: ActionError) -> Self {
        Self::Action(e)
    }
}
fn end(
    lease: AbsoluteDeadline,
    execute: &mut Execute<'_>,
) -> Result<AbsoluteDeadline, KernelCallError> {
    let now = BootMonotonicInstant::from_call_success(execute(
        TrapCall::clock_now(shell_entry::initial_handles()[2]).map_err(KernelCallError::Kernel)?,
    )?)?;
    if now.clock_epoch() != lease.clock_epoch || now.ticks() >= lease.ticks {
        return Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded));
    }
    let e = now
        .checked_add_ticks(shared::system_boot::ASSEMBLER_CALL_DEADLINE_TICKS)
        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))?;
    Ok(AbsoluteDeadline::new(
        e.ticks.min(lease.ticks),
        lease.clock_epoch,
    ))
}
fn close(h: &mut RawHandle, execute: &mut Execute<'_>) -> Result<(), KernelCallError> {
    if *h == RawHandle::INVALID {
        return Ok(());
    }
    let call = if h
        .decode()
        .is_some_and(|p| p.kind == HandleType::ServiceReference)
    {
        TrapCall::close_service_reference(*h)
    } else {
        TrapCall::close_initial_handle(*h)
    };
    execute(call.map_err(KernelCallError::Kernel)?)?.expect_empty()?;
    *h = RawHandle::INVALID;
    Ok(())
}
fn pair(execute: &mut Execute<'_>) -> Result<ByteChannelCreateSuccess, KernelCallError> {
    ByteChannelCreateSuccess::from_call_success(execute(
        TrapCall::process_create_byte_channel(shell_entry::initial_handles()[0])
            .map_err(KernelCallError::Kernel)?,
    )?)
}
fn words<'a>(
    bytes: &'a [u8],
    tokens: &[Token],
    stage: &Stage,
    args: &mut [&'a [u8]; shared::startup_abi::STARTUP_ARG_MAX_COUNT],
) -> Result<usize, Failure> {
    let mut i = stage.start;
    let mut count = 0;
    while i < stage.end {
        if tokens[i].kind == TokenKind::Word {
            let t = tokens[i];
            args[count] = &bytes[t.start..t.start + t.len];
            count += 1;
            i += 1;
        } else {
            i += 2;
        }
    }
    if count == 0 {
        Err(Failure::Arguments)
    } else {
        Ok(count)
    }
}
fn build(
    state: &mut State,
    bytes: &[u8],
    tokens: &[Token],
    client: &Client,
    lease: AbsoluteDeadline,
    body: &mut [u8; 4096],
    page: &mut [u8; 4096],
    execute: &mut Execute<'_>,
) -> Result<(), Failure> {
    state.count = 0;
    state.length = 0;
    state.offset = 0;
    let mut start = 0;
    for i in 0..=tokens.len() {
        if i == tokens.len() || tokens[i].kind == TokenKind::Pipe {
            let stage = &mut state.stages[state.count];
            *stage = Stage {
                start,
                end: i,
                ..Stage::EMPTY
            };
            state.count += 1;
            start = i + 1;
            let mut args = [&[][..]; shared::startup_abi::STARTUP_ARG_MAX_COUNT];
            let n = words(bytes, tokens, stage, &mut args)?;
            client.lookup(
                args[0],
                &mut stage.target,
                page,
                end(lease, execute)?,
                execute,
            )?;
            let target =
                NativeTargetReference::parse(&stage.target).map_err(|_| Failure::Arguments)?;
            LaunchBody::encode(target, &args[..n], 1, body).ok_or(Failure::Arguments)?;
        }
    }
    Ok(())
}
fn file(node: Node, execute: &mut Execute<'_>) -> Result<File, Failure> {
    match node {
        Node::File(f) => Ok(f),
        other => {
            workspace_client::close_reference(other.reference(), execute)?;
            Err(Failure::Client(workspace_client::Error::Vfs(
                vfs::Status::NotFile,
            )))
        }
    }
}
fn open_output(
    vfs: &mut VfsClient,
    root: &Directory,
    cwd: &Directory,
    path: &[u8],
    lease: AbsoluteDeadline,
    execute: &mut Execute<'_>,
) -> Result<File, Failure> {
    let (base, path) = if let Some(relative) =
        workspace_client::VfsClient::user_data_relative(path)
    {
        (root, relative)
    } else if path.starts_with(b"/") {
        return Err(Failure::Arguments);
    } else {
        (cwd, path)
    };
    match vfs.open_path(
        base,
        path,
        vfs::WRITE_RIGHT,
        true,
        end(lease, execute)?,
        execute,
    ) {
        Ok(n) => file(n, execute),
        Err(workspace_client::Error::Vfs(vfs::Status::NotFound)) => {
            let split = path.iter().rposition(|b| *b == b'/');
            let (parent, name) = match split {
                None => (&b"."[..], path),
                Some(0) => (&b"/"[..], &path[1..]),
                Some(i) => (&path[..i], &path[i + 1..]),
            };
            let directory = vfs.open_directory(
                base,
                parent,
                vfs::WRITE_RIGHT,
                end(lease, execute)?,
                execute,
            )?;
            let result = vfs.touch(
                &directory,
                name,
                vfs::WRITE_RIGHT,
                end(lease, execute)?,
                execute,
            );
            directory.close(execute)?;
            Ok(result?)
        }
        Err(e) => Err(e.into()),
    }
}
fn prepare(
    state: &mut State,
    bytes: &[u8],
    tokens: &[Token],
    root: &Directory,
    cwd: &Directory,
    vfs: &mut VfsClient,
    lease: AbsoluteDeadline,
    execute: &mut Execute<'_>,
) -> Result<(), Failure> {
    let input = pair(execute)?;
    state.stages[0].stdio[0] = input.source();
    state.stages[0].peers[0] = input.sink();
    for i in 0..state.count {
        let output = pair(execute)?;
        state.stages[i].stdio[1] = output.sink();
        if i + 1 < state.count {
            state.stages[i + 1].stdio[0] = output.source();
        } else {
            state.stages[i].peers[1] = output.source();
        }
        let error = pair(execute)?;
        state.stages[i].stdio[2] = error.sink();
        state.stages[i].peers[2] = error.source();
    }
    for i in 0..state.count {
        let stage = &mut state.stages[i];
        let mut t = stage.start;
        while t < stage.end {
            let kind = tokens[t].kind;
            if kind == TokenKind::Word {
                t += 1;
                continue;
            }
            let next = tokens.get(t + 1).ok_or(Failure::Arguments)?;
            let path = &bytes[next.start..next.start + next.len];
            if kind == TokenKind::InputRedirect {
                let (base, path) = if let Some(relative) =
                    workspace_client::VfsClient::user_data_relative(path)
                {
                    (root, relative)
                } else if path.starts_with(b"/") {
                    return Err(Failure::Arguments);
                } else {
                    (cwd, path)
                };
                let f = file(
                    vfs.open_path(
                        base,
                        path,
                        vfs::READ_RIGHT,
                        true,
                        end(lease, execute)?,
                        execute,
                    )?,
                    execute,
                )?;
                close(&mut stage.input, execute)?;
                stage.input = f.reference();
                if stage.peers[0] == RawHandle::INVALID {
                    close(&mut stage.stdio[0], execute)?;
                    let p = pair(execute)?;
                    stage.stdio[0] = p.source();
                    stage.peers[0] = p.sink();
                }
            } else {
                let f = open_output(vfs, root, cwd, path, lease, execute)?;
                close(&mut stage.output, execute)?;
                stage.output = f.reference();
                stage.append = kind == TokenKind::AppendRedirect;
                if !stage.append {
                    vfs.truncate(&f, 0, end(lease, execute)?, execute)?;
                }
                if stage.peers[1] == RawHandle::INVALID {
                    close(&mut stage.stdio[1], execute)?;
                    let p = pair(execute)?;
                    stage.stdio[1] = p.sink();
                    stage.peers[1] = p.source();
                }
            }
            t += 2;
        }
    }
    Ok(())
}
fn retryable(e: &ActionError) -> bool {
    matches!(
        e,
        ActionError::Status(NamespaceStatus::Unavailable)
            | ActionError::Kernel(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
    )
}
fn launch(
    state: &mut State,
    bytes: &[u8],
    tokens: &[Token],
    client: &Client,
    vfs: &mut VfsClient,
    cwd: &Directory,
    mut environment: Option<(
        &mut workspace_client::EnvironmentClient,
        &workspace_client::EnvironmentSession,
    )>,
    key: &mut u64,
    lease: AbsoluteDeadline,
    body: &mut [u8; 4096],
    page: &mut [u8; 4096],
    execute: &mut Execute<'_>,
) -> Result<(), Failure> {
    let foreground_epoch = key.checked_add(1).filter(|k| *k != 0)
        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))?;
    for stage in &mut state.stages[..state.count] {
        let mut args = [&[][..]; shared::startup_abi::STARTUP_ARG_MAX_COUNT];
        let n = words(bytes, tokens, stage, &mut args)?;
        let target = NativeTargetReference::parse(&stage.target).map_err(|_| Failure::Arguments)?;
        // Acquire only this stage's Move context. Keeping every cwd/Session up front leaves
        // no caller slot for the original body, descriptor and Invocation at three stages.
        stage.stdio[3] = if target.action.name == "env" {
            let (client, session) = environment.as_mut().ok_or(Failure::Arguments)?;
            client.share_session(session, end(lease, execute)?, execute)?
        } else {
            vfs.open_directory(cwd, b".", vfs::ALL_RIGHTS, end(lease, execute)?, execute)?
                .reference()
        };
        let n = LaunchBody::encode(target, &args[..n], foreground_epoch, body).ok_or(Failure::Arguments)?;
        *key = key
            .checked_add(1)
            .filter(|k| *k != 0)
            .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))?;
        let result = client.launch(
            &body[..n],
            *key,
            stage.stdio,
            lease,
            page,
            end(lease, execute)?,
            execute,
        );
        let receipt = match result {
            Ok(r) => r,
            Err(ActionError::Unknown(_)) => {
                // Ownership is unknown until this exact original key resolves. Never Close
                // these raw values as if the Move had been rejected/restored.
                stage.stdio = [RawHandle::INVALID; 4];
                loop {
                    match client.observe_key(*key, page, end(lease, execute)?, execute) {
                        Ok(o) => {
                            stage.status = o.completion.map(|record| record.termination.status);
                            break o.receipt;
                        }
                        Err(e) if retryable(&e) => {
                            execute(TrapCall::yield_now())?.expect_empty()?
                        }
                        Err(e) => {
                            return Err(Failure::Kernel(match e {
                                ActionError::Kernel(e)
                                | ActionError::Unknown(e)
                                | ActionError::NotSubmitted(e) => e,
                                _ => KernelCallError::NonCanonicalSuccess,
                            }))
                        }
                    }
                }
            }
            Err(e @ ActionError::Status(_)) => {
                stage.stdio = [RawHandle::INVALID; 4];
                return Err(e.into());
            }
            Err(e) => return Err(e.into()),
        };
        stage.receipt = Some(receipt);
        stage.stdio = [RawHandle::INVALID; 4];
    }
    Ok(())
}
fn stop(
    state: &mut State,
    client: &Client,
    lease: AbsoluteDeadline,
    page: &mut [u8; 4096],
    execute: &mut Execute<'_>,
) -> Result<(), Failure> {
    state.length = 0;
    state.offset = 0;
    for stage in &mut state.stages[..state.count] {
        close(&mut stage.peers[0], execute)?;
        if let Some(r) = stage.receipt {
            if stage.status.is_none() {
                match client.stop(r, page, end(lease, execute)?, execute) {
                    Ok(()) => {}
                    Err(ActionError::Kernel(KernelCallError::Kernel(
                        KernelStatus::DeadlineExceeded,
                    ))) => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
    }
    Ok(())
}
fn cleanup(
    state: &mut State,
    unstarted: bool,
    execute: &mut Execute<'_>,
) -> Result<(), KernelCallError> {
    for stage in &mut state.stages[..state.count] {
        for h in &mut stage.stdio {
            close(h, execute)?;
        }
        if !unstarted || stage.receipt.is_none() {
            for h in &mut stage.peers {
                close(h, execute)?;
            }
            close(&mut stage.input, execute)?;
            close(&mut stage.output, execute)?;
        }
    }
    Ok(())
}
fn report(
    failure: Failure,
    state: &State,
    page: &mut [u8; 4096],
    execute: &mut Execute<'_>,
) -> Result<u64, KernelCallError> {
    let message = match failure {
        Failure::Kernel(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
        | Failure::Action(ActionError::NotSubmitted(KernelCallError::Kernel(
            KernelStatus::ResourceExhausted,
        ))) => b"shell: resources exhausted\r\n" as &[u8],
        Failure::Action(ActionError::Status(NamespaceStatus::NotVisible)) => {
            b"shell: command not found\r\n"
        }
        Failure::Action(ActionError::Status(_)) => b"shell: action unavailable\r\n",
        Failure::Arguments | Failure::Action(ActionError::Input) => {
            b"shell: invalid or oversized arguments\r\n"
        }
        Failure::Client(workspace_client::Error::Input | workspace_client::Error::Vfs(_)) => {
            b"shell: redirection failed\r\n"
        }
        Failure::Kernel(e)
        | Failure::Action(
            ActionError::Kernel(e) | ActionError::Unknown(e) | ActionError::NotSubmitted(e),
        )
        | Failure::Client(workspace_client::Error::Kernel(e)) => return Err(e),
        _ => return Err(KernelCallError::NonCanonicalSuccess),
    };
    write(shell_entry::initial_handles()[5], message, page, execute)?;
    let committed = state.stages[..state.count]
        .iter()
        .map(|s| s.written)
        .sum::<u64>();
    if committed != 0 {
        let mut digits = [0; 20];
        let mut at = 20;
        let mut n = committed;
        loop {
            at -= 1;
            digits[at] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        write(
            shell_entry::initial_handles()[5],
            b"shell: redirection committed at least ",
            page,
            execute,
        )?;
        write(
            shell_entry::initial_handles()[5],
            &digits[at..],
            page,
            execute,
        )?;
        write(
            shell_entry::initial_handles()[5],
            b" bytes\r\n",
            page,
            execute,
        )?;
    }
    Ok(1)
}
struct Interests {
    specs: [WaitSpec; MAX_WAIT_SPECS as usize],
    count: usize,
    overflow: bool,
}
impl Interests {
    fn new() -> Self {
        Self {
            specs: [WaitSpec {
                target: RawHandle::INVALID,
                expected: 0,
                interests: 0,
                flags: 0,
                user_key: 0,
            }; MAX_WAIT_SPECS as usize],
            count: 0,
            overflow: false,
        }
    }
    fn add(&mut self, h: RawHandle, r: ByteIoResult, interests: u32) {
        if self.count == self.specs.len() {
            self.overflow = true;
            return;
        }
        self.specs[self.count] = WaitSpec {
            target: h,
            expected: r.readiness_sequence,
            interests,
            flags: 0,
            user_key: 0,
        };
        self.count += 1;
    }
    fn wait(
        &self,
        page: &mut [u8; 4096],
        end: AbsoluteDeadline,
        execute: &mut Execute<'_>,
    ) -> Result<(), KernelCallError> {
        if self.count == 0 || self.overflow {
            return execute(TrapCall::yield_now())?.expect_empty();
        }
        let mut bytes = [0; MAX_WAIT_SPECS as usize * WaitSpec::BYTE_LEN];
        for (i, s) in self.specs[..self.count].iter().enumerate() {
            bytes[i * 32..i * 32 + 32].copy_from_slice(&s.to_le_bytes());
        }
        let b = io::snapshot_public_descriptor(
            shell_entry::initial_handles()[0],
            &bytes[..self.count * 32],
            page,
            end,
            &mut |c| execute(c),
        )?;
        let result = execute(
            TrapCall::wait_many(b.handle(), self.count as u8, end)
                .map_err(KernelCallError::Kernel)?,
        )
        .and_then(|r| WaitManyResult::from_call_success(r, self.count as u8));
        execute(TrapCall::close_control_buffer(b.handle()).map_err(KernelCallError::Kernel)?)?
            .expect_empty()?;
        match result {
            Ok(_) | Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)) => Ok(()),
            Err(e) => Err(e),
        }
    }
}
fn pump(
    state: &mut State,
    client: &Client,
    vfs: &mut VfsClient,
    lease: AbsoluteDeadline,
    mut abort: bool,
    skip_lf: &mut bool,
    page: &mut [u8; 4096],
    execute: &mut Execute<'_>,
) -> Result<(), Failure> {
    let h = shell_entry::initial_handles();
    loop {
        let mut progress = false;
        let mut interests = Interests::new();
        let mut all = true;
        for stage in &mut state.stages[..state.count] {
            let Some(receipt) = stage.receipt else {
                continue;
            };
            if stage.status.is_none() {
                let o = loop {
                    match client.observe(receipt, page, end(lease, execute)?, execute) {
                        Ok(o) => break o,
                        Err(e) if retryable(&e) => {
                            execute(TrapCall::yield_now())?.expect_empty()?
                        }
                        Err(e) => return Err(e.into()),
                    }
                };
                stage.status = o.completion.map(|record| record.termination.status);
            }
            if stage.status.is_some() {
                close(&mut stage.peers[0], execute)?;
            }
            for i in 0..2 {
                let peer = stage.peers[i + 1];
                if peer == RawHandle::INVALID || stage.eof[i] {
                    continue;
                }
                let mut bytes = [0; 256];
                let r = execute(
                    TrapCall::byte_source_read(peer, bytes.as_mut_ptr() as u64, 256)
                        .map_err(KernelCallError::Kernel)?,
                )?;
                let r = ByteIoResult::from_read_words(r.words, 256)
                    .ok_or(KernelCallError::NonCanonicalSuccess)?;
                match r.kind {
                    ByteIoOutcomeKind::Bytes => {
                        progress = true;
                        let mut data = &bytes[..r.count as usize];
                        if i == 0 && stage.output != RawHandle::INVALID {
                            if !abort {
                                let f = File::from_reference(stage.output)?;
                                while !data.is_empty() {
                                    let n = if stage.append {
                                        vfs.append(&f, data, end(lease, execute)?, execute)?
                                    } else {
                                        vfs.write(
                                            &f,
                                            stage.written,
                                            data,
                                            end(lease, execute)?,
                                            execute,
                                        )?
                                    };
                                    stage.written = stage
                                        .written
                                        .checked_add(n as u64)
                                        .ok_or(Failure::Arguments)?;
                                    data = &data[n..];
                                }
                            }
                        } else {
                            write(h[i + 4], data, page, execute)?;
                        }
                    }
                    ByteIoOutcomeKind::EndOfFile => {
                        stage.eof[i] = true;
                        progress = true;
                    }
                    ByteIoOutcomeKind::WouldBlock => {
                        interests.add(peer, r, BYTE_SOURCE_READABLE | BYTE_SOURCE_EOF)
                    }
                    _ => return Err(KernelCallError::NonCanonicalSuccess.into()),
                }
            }
            all &= stage.status.is_some()
                && (stage.peers[1] == RawHandle::INVALID || stage.eof[0])
                && (stage.peers[2] == RawHandle::INVALID || stage.eof[1]);
        }
        if all {
            return Ok(());
        }
        if !abort && state.offset == state.length {
            state.length = 0;
            state.offset = 0;
            for i in 0..state.count {
                let stage = &mut state.stages[i];
                let peer = stage.peers[0];
                if peer == RawHandle::INVALID || stage.status.is_some() {
                    continue;
                }
                if stage.input != RawHandle::INVALID {
                    let f = File::from_reference(stage.input)?;
                    let n = vfs.read(
                        &f,
                        stage.read_at,
                        &mut state.pending,
                        end(lease, execute)?,
                        execute,
                    )?;
                    if n == 0 {
                        close(&mut stage.peers[0], execute)?;
                        progress = true;
                        continue;
                    }
                    stage.read_at = stage
                        .read_at
                        .checked_add(n as u64)
                        .ok_or(Failure::Arguments)?;
                    state.length = n;
                    state.owner = i;
                    progress = true;
                    break;
                }
                let r = execute(
                    TrapCall::byte_source_read(h[3], state.pending.as_mut_ptr() as u64, 256)
                        .map_err(KernelCallError::Kernel)?,
                )?;
                let r = ByteIoResult::from_read_words(r.words, 256)
                    .ok_or(KernelCallError::NonCanonicalSuccess)?;
                match r.kind {
                    ByteIoOutcomeKind::Bytes => {
                        state.owner = i;
                        state.length = r.count as usize;
                        progress = true;
                        if *skip_lf {
                            *skip_lf = false;
                            if state.pending[0] == b'\n' {
                                state.offset = 1;
                            }
                        }
                        if state.pending[state.offset..state.length].contains(&3) {
                            abort = true;
                            stop(state, client, lease, page, execute)?;
                        }
                        break;
                    }
                    ByteIoOutcomeKind::EndOfFile => {
                        close(&mut stage.peers[0], execute)?;
                        progress = true;
                    }
                    ByteIoOutcomeKind::WouldBlock => {
                        interests.add(h[3], r, BYTE_SOURCE_READABLE | BYTE_SOURCE_EOF)
                    }
                    _ => return Err(KernelCallError::NonCanonicalSuccess.into()),
                }
            }
        }
        if !abort && state.offset < state.length {
            let stage = &mut state.stages[state.owner];
            let peer = stage.peers[0];
            if peer == RawHandle::INVALID {
                state.offset = 0;
                state.length = 0;
            } else {
                let n = state.length - state.offset;
                let r = execute(
                    TrapCall::byte_sink_write(
                        peer,
                        state.pending[state.offset..state.length].as_ptr() as u64,
                        n as u64,
                    )
                    .map_err(KernelCallError::Kernel)?,
                )?;
                let r = ByteIoResult::from_write_words(r.words, n as u64)
                    .ok_or(KernelCallError::NonCanonicalSuccess)?;
                match r.kind {
                    ByteIoOutcomeKind::Bytes => {
                        state.offset += r.count as usize;
                        progress = true;
                    }
                    ByteIoOutcomeKind::BrokenStream => {
                        close(&mut stage.peers[0], execute)?;
                        state.length = 0;
                        state.offset = 0;
                        progress = true;
                    }
                    ByteIoOutcomeKind::WouldBlock => interests.add(peer, r, BYTE_SINK_BROKEN),
                    _ => return Err(KernelCallError::NonCanonicalSuccess.into()),
                }
            }
        }
        if !progress {
            interests.wait(page, end(lease, execute)?, execute)?;
        }
    }
}
/// Preparation has no stage-count policy beyond the parser's capacity. The original Kernel's
/// actual table/resource limits decide admission; every prepared cap is closed on exhaustion.
pub fn run(
    state: &mut State,
    bytes: &[u8],
    tokens: &[Token],
    root: &Directory,
    cwd: &Directory,
    vfs: &mut VfsClient,
    environment:Option<(&mut workspace_client::EnvironmentClient,&workspace_client::EnvironmentSession)>,
    key: &mut u64,
    skip_lf: &mut bool,
    body: &mut [u8; 4096],
    page: &mut [u8; 4096],
    execute: &mut Execute<'_>,
) -> Result<u64, KernelCallError> {
    let h = shell_entry::initial_handles();
    let client = Client::new(h[0], h[1], h[2]).unwrap();
    let lease = client.lease_end(execute).map_err(|e| match e {
        ActionError::Kernel(e) => e,
        _ => KernelCallError::NonCanonicalSuccess,
    })?;
    if let Err(e) = build(state, bytes, tokens, &client, lease, body, page, execute)
        .and_then(|()| prepare(state, bytes, tokens, root, cwd, vfs, lease, execute))
    {
        cleanup(state, false, execute)?;
        return report(e, state, page, execute);
    }
    if let Err(e) = launch(
        state, bytes, tokens, &client, vfs, cwd, environment, key, lease, body, page, execute,
    ) {
        stop(state, &client, lease, page, execute)
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
        cleanup(state, true, execute)?;
        pump(state, &client, vfs, lease, true, skip_lf, page, execute)
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
        cleanup(state, false, execute)?;
        return report(e, state, page, execute);
    }
    match pump(state, &client, vfs, lease, false, skip_lf, page, execute) {
        Ok(()) => {
            let status = state.stages[state.count - 1].status.unwrap();
            cleanup(state, false, execute)?;
            Ok(status)
        }
        Err(e) => {
            stop(state, &client, lease, page, execute)
                .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
            pump(state, &client, vfs, lease, true, skip_lf, page, execute)
                .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
            cleanup(state, false, execute)?;
            report(e, state, page, execute)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{collections::BTreeMap, vec::Vec};
    use runtime_native::trap::KernelCallSuccess;
    use shared::{
        completion_record::*,
        namespace::user_actions::*,
        native_action::{DeploymentRealm, NativeActionReference},
        vfs_service as vfs,
    };
    #[repr(align(4096))]
    struct Page([u8; 4096]);
    fn h(s: u32, k: HandleType) -> RawHandle {
        RawHandle::new(s, 1, k).unwrap()
    }
    fn completion(status: u64) -> [u8; COMPLETION_RECORD_BYTES] {
        let identity = CompletionExitIdentity {
            process: CompletionObjectIdentity {
                kind: HandleType::Process,
                slot: 70,
                generation: 2,
            },
            exit: 3,
        };
        let record = CompletionRecordObservation {
            identity,
            termination: CompletionTermination {
                identity,
                cause: CompletionCause::ExitDeclared,
                actor: CompletionActor::ProcessSelf,
                status,
                lifecycle_epoch: 43,
                address_space: Some((1, 1)),
                context: None,
                attachment_count: 0,
                attachments: [None; 32],
            },
            finalized: CompletionFinalized {
                identity,
                threads_released: 1,
                handles_closed: 9,
            },
            handle_table_closure: CompletionHandleClosure {
                identity,
                pre_close_snapshot: [1; 32],
                post_close_snapshot: [2; 32],
                closed_handle_count: 9,
            },
            address_space_closure: CompletionAddressSpaceClosure {
                identity,
                lifecycle_epoch: 43,
                address_space: (1, 1),
                previous_generation: 1,
                outcome: CompletionAddressSpaceOutcome::Reclaimed { next_generation: 2 },
                asid: 1,
                root_index: 0,
                root_generation: 1,
                root_gpa: 0,
                target_harts: 1,
                closure_digest: [0; 32],
                initial_layout_seal_digest: [0; 32],
                page_set_digest: [0; 32],
                disposition_digest: [0; 32],
                vm_leaf_digest: [0; 32],
                resident_detach_digest: [0; 32],
                scrubbed_digest: [0; 32],
                leaf_count: 0,
                unique_page_count: 0,
                scrub_page_count: 0,
                retained_page_count: 0,
                remaining_attachment_count: 0,
                remaining_owner_count: 0,
                details: CompletionAddressSpaceDetails::Published {
                    historic_owner: (1, 1),
                    pending_count: 0,
                    thread_set_digest: [0; 32],
                    current_view_count: 0,
                    current_view_digest: [0; 32],
                    release_digest: [0; 32],
                },
            },
            ipc_closure: Some(identity),
            device_closure: None,
        };
        let mut bytes = [0; COMPLETION_RECORD_BYTES];
        record.encode_into(&mut bytes).unwrap();
        bytes
    }
    struct Driver {
        snapshots: BTreeMap<u64, Vec<u8>>,
        next: u32,
        pending: Option<InvocationResultEnvelope>,
        pairs: u32,
        launches: usize,
        queries: usize,
        observes: usize,
        lost: bool,
        target: [u8; TARGET_BYTES],
        completion: [u8; COMPLETION_RECORD_BYTES],
        exit_status: u64,
        read_offsets: Vec<usize>,
        out_at: usize,
        err_at: usize,
        output: Vec<u8>,
        errors: Vec<u8>,
        closed: Vec<RawHandle>,
        vfs_page: *mut u8,
        mode: u8,
        opened: u32,
        stopped: Vec<[u64; 2]>,
        input_bytes: Vec<u8>,
        appended: Vec<u8>,
        truncated: usize,
        live: usize,
        peak: usize,
    }
    impl Driver {
        fn acquire(&mut self, count: usize) {
            if self.mode == 6 {
                assert!(
                    self.live + count <= 32,
                    "actual Shell handle table full: {} + {count}", self.live
                );
                self.live += count;
                self.peak = self.peak.max(self.live);
            }
        }
        fn release(&mut self, count: usize) {
            if self.mode == 6 {
                self.live = self.live.checked_sub(count).unwrap();
            }
        }
        fn buffer(&mut self, bytes: &[u8]) -> RawHandle {
            self.acquire(1);
            let b = h(self.next, HandleType::Buffer);
            self.next += 1;
            assert!(self.snapshots.insert(b.raw(), bytes.to_vec()).is_none());
            b
        }
        fn reply(&mut self, words: [u64; 2], buffer: Option<RawHandle>) -> KernelCallSuccess {
            let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
            let n = if let Some(b) = buffer {
                attachments[0] = b;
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
            let ok = |words| Ok(KernelCallSuccess { words });
            let c = match decode_request(c.call() as u64, c.words()).unwrap() {
                DecodedKernelRequest::WaitControl(_) => {
                    if self.lost {
                        self.lost = false;
                        return Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded));
                    }
                    return ok([0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)]);
                }
                DecodedKernelRequest::CapInvoke(c) => c,
                _ => panic!("unexpected trap"),
            };
            let op = c.control.operation();
            if c.target == h(2, HandleType::Clock) {
                return ok([100, 1, 10_000_000]);
            }
            if op == META_OPERATION_CLOSE {
                self.release(1);
                if c.target == h(60, HandleType::Invocation) {
                    self.pending.take().unwrap();
                } else if c.target.decode().unwrap().kind == HandleType::Buffer {
                    assert!(self.snapshots.remove(&c.target.raw()).is_some());
                } else {
                    self.closed.push(c.target);
                }
                return ok([0; 3]);
            }
            if c.target == h(0, HandleType::Process) {
                if op == PROCESS_OPERATION_CREATE_BYTE_CHANNEL {
                    if self.mode == 3 && self.pairs == 3 {
                        return Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted));
                    }
                    self.acquire(2);
                    let slot = 80 + self.pairs * 2;
                    self.pairs += 1;
                    return ok([
                        h(slot, HandleType::ByteSource).raw(),
                        h(slot + 1, HandleType::ByteSink).raw(),
                        0,
                    ]);
                }
                assert_eq!(op, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER);
                let bytes = unsafe {
                    core::slice::from_raw_parts(
                        c.inline_words[0] as *const u8,
                        c.inline_words[1] as usize,
                    )
                };
                let b = self.buffer(bytes);
                return ok([b.raw(), bytes.len() as u64, 0]);
            }
            if c.target == h(60, HandleType::Invocation) {
                if op == INVOCATION_OPERATION_CANCEL {
                    return Err(KernelCallError::Kernel(KernelStatus::AlreadyCompleted));
                }
                assert_eq!(op, INVOCATION_OPERATION_TAKE_RESULT);
                let out = unsafe {
                    core::slice::from_raw_parts_mut(
                        c.inline_words[0] as *mut u8,
                        c.inline_words[1] as usize,
                    )
                };
                return ok([self.pending.unwrap().encode(out).unwrap() as u64, 0, 0]);
            }
            if c.target.decode().unwrap().kind == HandleType::Buffer {
                assert_eq!(op, BUFFER_OPERATION_READ_CONTROL);
                let offset = (c.inline_words[1] >> 32) as usize;
                let n = c.inline_words[1] as u32 as usize;
                assert!(n <= BUFFER_CONTROL_READ_MAX_BYTES);
                let bytes = &self.snapshots[&c.target.raw()];
                if bytes.len() == COMPLETION_RECORD_BYTES {
                    self.read_offsets.push(offset);
                }
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        bytes[offset..offset + n].as_ptr(),
                        c.inline_words[0] as *mut u8,
                        n,
                    );
                }
                return ok([n as u64, 0, 0]);
            }
            if c.target == h(1, HandleType::Namespace) {
                if op == shared::namespace::DESCRIBE_GRANT {
                    return ok([1_000_000_000_000, 1, 900_000_000_000]);
                }
                shared::namespace::validate_request(c).unwrap();
                // InvokeStart preflights a free caller slot before committing the four Moves.
                self.acquire(1);
                let d = &self.snapshots[&c.descriptor.raw()];
                let a = |i: usize| {
                    HandleAttachment::from_le_bytes(d[32 + i * 40..72 + i * 40].try_into().unwrap())
                };
                assert_eq!(a(0).handle, c.target);
                assert_eq!(a(0).rights, 0);
                match op {
                    USER_LOOKUP => {
                        assert_eq!(&self.snapshots[&a(1).handle.raw()][..], b"cat");
                        let target = self.target;
                        let b = self.buffer(&target);
                        return Ok(self.reply([TARGET_BYTES as u64, 0], Some(b)));
                    }
                    USER_LAUNCH => {
                        self.launches += 1;
                        assert_eq!(c.inline_words[1], self.launches as u64);
                        let body = LaunchBody::parse(&self.snapshots[&a(1).handle.raw()]).unwrap();
                        assert_eq!(
                            body.target(),
                            NativeTargetReference::parse(&self.target).unwrap()
                        );
                        assert_eq!(body.arg(0), Some(&b"cat"[..]));
                        if self.mode == 4 {
                            assert_eq!(body.argc(), 1);
                        } else {
                            assert_eq!(body.arg(1), Some(&b"note"[..]));
                        }
                        let expected = if self.mode == 6 {
                            let i = self.launches as u32 - 1;
                            [
                                h(if i == 0 { 80 } else { 82 + (i - 1) * 4 }, HandleType::ByteSource),
                                h(83 + i * 4, HandleType::ByteSink),
                                h(85 + i * 4, HandleType::ByteSink),
                                h(201 + i, HandleType::ServiceReference),
                            ]
                        } else if self.launches == 1 {
                            [
                                h(80, HandleType::ByteSource),
                                h(83, HandleType::ByteSink),
                                h(85, HandleType::ByteSink),
                                h(if self.mode == 4 { 204 } else { 201 }, HandleType::ServiceReference),
                            ]
                        } else {
                            [
                                h(82, HandleType::ByteSource),
                                h(87, HandleType::ByteSink),
                                h(89, HandleType::ByteSink),
                                h(202, HandleType::ServiceReference),
                            ]
                        };
                        assert_eq!(
                            [a(2).handle, a(3).handle, a(4).handle, a(5).handle],
                            expected
                        );
                        for i in 2..6 {
                            assert_eq!(a(i).transfer_mode, TransferMode::Move as u8);
                            assert_eq!(a(i).deadline_ticks, 1_000_000_000_000);
                            assert!(a(i).deadline_ticks > c.deadline.ticks);
                        }
                        if self.mode == 5 && self.launches == 2 {
                            return Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted));
                        }
                        self.release(4);
                        self.lost = self.launches == 1;
                        let result = self
                            .reply([16 + self.launches as u64, 41 + self.launches as u64], None);
                        if self.mode == 2 && self.launches == 2 {
                            self.pending.as_mut().unwrap().provider_status =
                                NamespaceStatus::Unavailable as u32;
                            self.pending.as_mut().unwrap().inline_words = [0; 2];
                        }
                        return Ok(result);
                    }
                    USER_OBSERVE => {
                        if c.inline_words[1] == 0 {
                            self.queries += 1;
                            assert_eq!(c.inline_words, [1, 0]);
                            return Ok(self.reply([17, 42], None));
                        }
                        self.observes += 1;
                        assert!((17..=19).contains(&c.inline_words[0])
                            && c.inline_words[1] == c.inline_words[0] + 25);
                        if self.mode == 4 && (self.input_bytes != b"input" || self.out_at != 5) {
                            return Ok(self.reply(c.inline_words, None));
                        }
                        let record = if self.mode == 1 {
                            completion(c.inline_words[0] - 16)
                        } else {
                            self.completion
                        };
                        let b = self.buffer(&record);
                        return Ok(self.reply(c.inline_words, Some(b)));
                    }
                    USER_STOP => {
                        self.stopped.push(c.inline_words);
                        return Ok(self.reply(c.inline_words, None));
                    }
                    _ => panic!("unexpected Namespace op"),
                }
            }
            if c.target == h(6, HandleType::Endpoint) {
                self.acquire(1);
                let d = &self.snapshots[&c.descriptor.raw()];
                let word =
                    |i: usize| u64::from_le_bytes(d[32 + i * 8..40 + i * 8].try_into().unwrap());
                if op == vfs::OPEN {
                    let a = HandleAttachment::from_le_bytes(d[136..176].try_into().unwrap());
                    assert_eq!(a.handle, h(200, HandleType::ServiceReference));
                    let path =
                        unsafe { core::slice::from_raw_parts(self.vfs_page, word(2) as usize) };
                    let directory = path == b".";
                    self.opened += 1;
                    self.acquire(1);
                    return Ok(self.reply(
                        [
                            if directory { 0 } else { self.opened as u64 },
                            if directory { 2 } else { 1 },
                        ],
                        Some(h(200 + self.opened, HandleType::ServiceReference)),
                    ));
                }
                if op == vfs::READ {
                    assert_eq!(self.mode, 4);
                    let at = word(3) as usize;
                    let data = b"input";
                    let n = (data.len() - at).min(2);
                    unsafe {
                        core::ptr::copy_nonoverlapping(data[at..].as_ptr(), self.vfs_page, n);
                    }
                    return Ok(self.reply([n as u64, 1], None));
                }
                if op == vfs::TRUNCATE {
                    assert_eq!(self.launches, 0);
                    self.truncated += 1;
                    return Ok(self.reply([0, 1], None));
                }
                assert_eq!(op, vfs::WRITE);
                assert_eq!(word(5), vfs::WRITE_APPEND);
                self.appended.push(unsafe { *self.vfs_page });
                return Ok(self.reply([1, 1], None));
            }
            if c.target == h(81, HandleType::ByteSink) {
                assert_eq!(self.mode, 4);
                self.input_bytes
                    .push(unsafe { *(c.inline_words[0] as *const u8) });
                return ok(ByteIoResult::bytes(1, 1).to_result_words());
            }
            let output_slot = if self.mode == 1 { 86 } else if self.mode == 6 { 90 } else { 82 };
            if c.target == h(output_slot, HandleType::ByteSource)
                || c.target == h(84, HandleType::ByteSource)
                || c.target == h(88, HandleType::ByteSource)
                || (self.mode == 6 && c.target == h(92, HandleType::ByteSource))
            {
                if c.target == h(88, HandleType::ByteSource) || c.target == h(92, HandleType::ByteSource) {
                    return ok(ByteIoResult::end_of_file(1).to_result_words());
                }
                let (bytes, at) = if c.target == h(output_slot, HandleType::ByteSource) {
                    (&b"hello"[..], &mut self.out_at)
                } else {
                    (&b"!"[..], &mut self.err_at)
                };
                if *at == bytes.len() {
                    return ok(ByteIoResult::end_of_file(1).to_result_words());
                }
                let n = (bytes.len() - *at).min(2);
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        bytes[*at..].as_ptr(),
                        c.inline_words[0] as *mut u8,
                        n,
                    );
                }
                *at += n;
                return ok(ByteIoResult::bytes(n as u64, 1).to_result_words());
            }
            if c.target == h(4, HandleType::ByteSink) || c.target == h(5, HandleType::ByteSink) {
                let n = (c.inline_words[1] as usize).min(1);
                let bytes =
                    unsafe { core::slice::from_raw_parts(c.inline_words[0] as *const u8, n) };
                if c.target == h(4, HandleType::ByteSink) {
                    self.output.extend_from_slice(bytes);
                } else {
                    self.errors.extend_from_slice(bytes);
                }
                return ok(ByteIoResult::bytes(n as u64, 1).to_result_words());
            }
            panic!("unexpected cap: {:?}", c)
        }
    }
    fn execute_line(line: &str, mode: u8) -> Driver {
        let mut control = Page([0; 4096]);
        let mut bulk = Page([0; 4096]);
        let mut body = [0; 4096];
        let mut target = [0; TARGET_BYTES];
        NativeTargetReference {
            assembly_object_id: [1; 32],
            action: NativeActionReference {
                source_object_id: [2; 32],
                realm: DeploymentRealm::User(7),
                name: "cat",
            },
        }
        .encode_into(&mut target)
        .unwrap();
        let mut d = Driver {
            snapshots: BTreeMap::new(),
            next: 1000,
            pending: None,
            pairs: 0,
            launches: 0,
            queries: 0,
            observes: 0,
            lost: false,
            target,
            completion: completion(0),
            exit_status: 0,
            read_offsets: Vec::new(),
            out_at: 0,
            err_at: 0,
            output: Vec::new(),
            errors: Vec::new(),
            closed: Vec::new(),
            vfs_page: bulk.0.as_mut_ptr(),
            mode: 0,
            opened: 0,
            stopped: Vec::new(),
            input_bytes: Vec::new(),
            appended: Vec::new(),
            truncated: 0,
            // ABI35: nine initial slots, two MM windows, root/cwd and retained Env Session.
            // refresh_environment closes its temporary EnvView before command dispatch.
            live: 14,
            peak: 14,
        };
        let mut vfs = unsafe {
            VfsClient::new(
                h(0, HandleType::Process),
                h(2, HandleType::Clock),
                h(6, HandleType::Endpoint),
                h(24, HandleType::Buffer),
                bulk.0.as_mut_ptr(),
                RawHandle::INVALID,
            )
        }
        .unwrap();
        let cwd = Directory::from_reference(h(200, HandleType::ServiceReference)).unwrap();
        let mut key = 0;
        let mut skip = false;
        let mut action = State::new();
        d.mode = mode;
        let mut bytes = [0; 4096];
        let mut tokens = [Token {
            kind: TokenKind::Word,
            start: 0,
            len: 0,
        }; 256];
        let parsed = crate::shell_syntax::parse(line, |_| None, &mut bytes, &mut tokens).unwrap();
        d.exit_status = run(
            &mut action,
            parsed.bytes,
            parsed.tokens,
            &cwd,
            &cwd,
            &mut vfs,
            None,
            &mut key,
            &mut skip,
            &mut body,
            &mut control.0,
            &mut |c| d.call(c),
        )
        .unwrap();
        assert_eq!(key, d.launches as u64);
        assert!(d.snapshots.is_empty());
        assert!(d.pending.is_none());
        d
    }
    #[test]
    fn real_sdk_lookup_one_unknown_launch_original_observe_and_partial_streams() {
        let d = execute_line("cat note", 0);
        assert_eq!((d.launches, d.queries, d.pairs), (1, 1, 3));
        assert!(d.observes > 0);
        assert_eq!(&d.output, b"hello");
        assert_eq!(&d.errors, b"!");
        assert_eq!(
            d.closed,
            [
                h(81, HandleType::ByteSink),
                h(82, HandleType::ByteSource),
                h(84, HandleType::ByteSource)
            ]
        );
        assert!(d.snapshots.is_empty());
        assert!(d.pending.is_none());
        assert!(d.read_offsets.chunks_exact(3).all(|v| v == [0, 480, 960]));
    }
    #[test]
    fn pipeline_direct_pipe_moves_and_partial_start_failure_closes_original_resources() {
        let success = execute_line("cat note | cat note", 1);
        assert_eq!((success.launches, success.pairs), (2, 5));
        assert_eq!(success.exit_status, 2);
        assert_eq!(&success.output, b"hello");
        assert!(success.stopped.is_empty());
        assert!(!success.closed.contains(&h(82, HandleType::ByteSource)));
        let failed = execute_line("cat note | cat note", 2);
        assert_eq!(failed.launches, 2);
        assert_eq!(failed.exit_status, 1);
        assert_eq!(failed.stopped, [[17, 42]]);
        assert!(failed.errors.ends_with(b"shell: action unavailable\r\n"));
        assert!(failed.closed.contains(&h(86, HandleType::ByteSource)));
        assert!(failed.closed.contains(&h(88, HandleType::ByteSource)));
        let not_submitted = execute_line("cat note | cat note", 5);
        assert_eq!(not_submitted.stopped, [[17, 42]]);
        for (slot, kind) in [
            (82, HandleType::ByteSource),
            (87, HandleType::ByteSink),
            (89, HandleType::ByteSink),
            (202, HandleType::ServiceReference),
        ] {
            assert!(not_submitted.closed.contains(&h(slot, kind)));
        }
        assert!(not_submitted
            .errors
            .ends_with(b"shell: resources exhausted\r\n"));
        let exhausted = execute_line("cat note | cat note", 3);
        assert_eq!(exhausted.launches, 0);
        assert_eq!(exhausted.exit_status, 1);
        assert_eq!(exhausted.pairs, 3);
        assert_eq!(exhausted.closed.len(), 6);
        assert_eq!(&exhausted.errors, b"shell: resources exhausted\r\n");
        for slot in [80, 82, 84] {
            assert!(exhausted.closed.contains(&h(slot, HandleType::ByteSource)));
            assert!(exhausted
                .closed
                .contains(&h(slot + 1, HandleType::ByteSink)));
        }
        assert!(!exhausted
            .closed
            .contains(&h(201, HandleType::ServiceReference)));
    }
    #[test]
    fn three_stage_pipeline_fits_actual_shell_32_entry_handle_table() {
        // Original Native SDK and pipeline, with canonical Host replies. The explicit count
        // models the real caller-table preflight before Move; it does not emulate child code.
        let d = execute_line("cat note | cat note | cat note", 6);
        assert_eq!((d.launches, d.pairs), (3, 7));
        assert_eq!((d.live, d.peak), (14, 32));
        assert_eq!(&d.output, b"hello");
        assert!(d.stopped.is_empty());
        assert!(d.errors == b"!");
        for slot in [82, 86] {
            assert!(!d.closed.contains(&h(slot, HandleType::ByteSource)));
        }
    }
    #[test]
    fn input_and_ordered_output_redirects_pump_actual_file_partial_counts() {
        let d = execute_line("cat < in > old >> out", 4);
        assert_eq!(d.truncated, 1);
        assert_eq!(&d.input_bytes, b"input");
        assert_eq!(&d.appended, b"hello");
        assert!(d.output.is_empty());
        assert!(d.closed.contains(&h(201, HandleType::ServiceReference)));
        assert!(d.closed.contains(&h(202, HandleType::ServiceReference)));
        assert!(d.closed.contains(&h(203, HandleType::ServiceReference)));
    }
}
