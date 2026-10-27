//! Allocation-free reads from the immutable content selected by one checked namespace.
//!
//! This is a business view over the retained packages, not a VFS authority or an IPC provider.

use alloc::{string::String, vec::Vec};
use package_native_core::dependency_bindings::ContentMount;
use shared::package_manifest::ObjectKind;

use crate::assembler_catalog::OwnedPackage;

const MAX_PATH_BYTES: usize = 480;
const MAX_PATH_COMPONENTS: usize = MAX_PATH_BYTES / 2;
const MAX_READ_BYTES: usize = 480;
const VISIBLE_ROOTS: [&str; 7] = ["app", "bin", "data", "deps", "mnt", "safe", "tmp"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadError {
    InvalidRequest,
    NotVisible,
    Input,
    Capacity,
}

#[derive(Debug, PartialEq, Eq)]
struct CachedObject {
    index: u16,
    path: String,
}

#[derive(Debug, PartialEq, Eq)]
struct MountSelection {
    path: String,
    node: u16,
    package_index: u16,
    objects: Vec<CachedObject>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NamespaceContentView {
    mounts: Vec<MountSelection>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Segment {
    start: u16,
    len: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PathNode {
    Missing,
    Directory,
    File { node: u16, object_index: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ObjectPathMatch {
    Exact,
    DirectoryPrefix,
    Other,
}

impl NamespaceContentView {
    /// Copy only checked mount locators and manifest object indices. Package records and their
    /// bytes remain owned by the original `OwnedPackage` array.
    pub(crate) fn from_checked(
        mounts: &[ContentMount<'_>],
        package_nodes: &[u16],
    ) -> Result<Self, ReadError> {
        let mut selected = Vec::new();
        selected
            .try_reserve_exact(mounts.len())
            .map_err(|_| ReadError::Capacity)?;
        let mut saw_app = false;
        let mut previous_path: Option<&str> = None;

        for mount in mounts {
            if !valid_mount_path(&mount.path)
                || previous_path.is_some_and(|previous| previous >= mount.path.as_str())
            {
                return Err(ReadError::Input);
            }
            previous_path = Some(&mount.path);
            if mount.path == "/app" {
                if saw_app {
                    return Err(ReadError::Input);
                }
                saw_app = true;
            }
            let mut objects = Vec::new();
            objects
                .try_reserve_exact(mount.objects.len())
                .map_err(|_| ReadError::Capacity)?;
            let mut previous_index = None;
            for (index, object) in &mount.objects {
                if previous_index.is_some_and(|previous| previous >= *index)
                    || object.kind == ObjectKind::Symlink
                    || !valid_object_path(object.path)
                {
                    return Err(ReadError::Input);
                }
                previous_index = Some(*index);
                let mut path = String::new();
                path.try_reserve_exact(object.path.len())
                    .map_err(|_| ReadError::Capacity)?;
                path.push_str(object.path);
                objects.push(CachedObject {
                    index: *index,
                    path,
                });
            }
            let mut path = String::new();
            path.try_reserve_exact(mount.path.len())
                .map_err(|_| ReadError::Capacity)?;
            path.push_str(&mount.path);
            selected.push(MountSelection {
                path,
                node: mount.node,
                package_index: *package_nodes
                    .get(mount.node as usize)
                    .ok_or(ReadError::Input)?,
                objects,
            });
        }
        if !saw_app {
            return Err(ReadError::Input);
        }
        Ok(Self { mounts: selected })
    }

    /// Resolve one immutable file and return its exact retained object bytes without allocating.
    pub(crate) fn read<'a>(
        &self,
        packages: &'a [OwnedPackage],
        path: &str,
        offset: u64,
        count: usize,
    ) -> Result<(&'a [u8], bool), ReadError> {
        validate_read_request(path, offset, count)?;

        let selected = walk_path(path, |components| self.classify(path, components))?;
        let PathNode::File { node, object_index } = selected else {
            return Err(ReadError::NotVisible);
        };
        let package_index = self
            .mounts
            .iter()
            .find(|mount| mount.node == node)
            .ok_or(ReadError::Input)?
            .package_index;
        let package = packages
            .get(package_index as usize)
            .ok_or(ReadError::Input)?;
        let bytes = package
            .objects()
            .get(object_index as usize)
            .ok_or(ReadError::Input)?
            .as_slice();
        if offset >= bytes.len() as u64 {
            return Ok((&bytes[bytes.len()..], true));
        }
        let start = offset as usize;
        let end = start + count.min(bytes.len() - start);
        Ok((&bytes[start..end], end == bytes.len()))
    }

    fn classify(&self, path: &str, components: &[Segment]) -> Result<PathNode, ReadError> {
        if components.is_empty() {
            return Ok(PathNode::Directory);
        }
        if components.len() == 1 {
            let root = component(path, components[0]);
            if VISIBLE_ROOTS.contains(&root) {
                return Ok(PathNode::Directory);
            }
            return Ok(PathNode::Missing);
        }

        for mount in &self.mounts {
            let mount_depth = mount
                .path
                .split('/')
                .filter(|part| !part.is_empty())
                .count();
            if components.len() < mount_depth
                || !matches_components(path, components, mount_depth, &mount.path)
            {
                continue;
            }
            if components.len() == mount_depth {
                return Ok(PathNode::Directory);
            }

            let relative = &components[mount_depth..];
            return classify_object_entries(
                mount.node,
                path,
                relative,
                mount
                    .objects
                    .iter()
                    .map(|object| Ok((object.index, object.path.as_str()))),
            );
        }
        Ok(PathNode::Missing)
    }
}

/// Walk components in order. Dot and parent components are handled only after the current node
/// is known to be a directory, so `/file/.` and `/file/..` cannot be normalized past the file.
fn walk_path(
    path: &str,
    mut classify: impl FnMut(&[Segment]) -> Result<PathNode, ReadError>,
) -> Result<PathNode, ReadError> {
    let mut components = [Segment::default(); MAX_PATH_COMPONENTS];
    let mut depth = 0usize;
    let mut cursor = 1usize;
    loop {
        let start = cursor;
        while cursor < path.len() && path.as_bytes()[cursor] != b'/' {
            cursor += 1;
        }
        let end = cursor;
        let current = &path[start..end];
        if current.is_empty() {
            if classify(&components[..depth])? != PathNode::Directory {
                return Err(ReadError::NotVisible);
            }
        } else if current == "." || current == ".." {
            if classify(&components[..depth])? != PathNode::Directory {
                return Err(ReadError::NotVisible);
            }
            if current == ".." && depth != 0 {
                depth -= 1;
            }
        } else {
            if classify(&components[..depth])? != PathNode::Directory {
                return Err(ReadError::NotVisible);
            }
            if depth == MAX_PATH_COMPONENTS {
                return Err(ReadError::Capacity);
            }
            components[depth] = Segment {
                start: u16::try_from(start).map_err(|_| ReadError::Capacity)?,
                len: u16::try_from(end - start).map_err(|_| ReadError::Capacity)?,
            };
            depth += 1;
            if classify(&components[..depth])? == PathNode::Missing {
                return Err(ReadError::NotVisible);
            }
        }
        if cursor == path.len() {
            break;
        }
        cursor += 1;
    }
    classify(&components[..depth])
}

fn component(path: &str, segment: Segment) -> &str {
    let start = usize::from(segment.start);
    &path[start..start + usize::from(segment.len)]
}

fn validate_read_request(path: &str, offset: u64, count: usize) -> Result<(), ReadError> {
    if path.is_empty()
        || path.len() > MAX_PATH_BYTES
        || !path.starts_with('/')
        || path.as_bytes().contains(&0)
        || count == 0
        || count > MAX_READ_BYTES
        || offset
            .checked_add(u64::try_from(count).map_err(|_| ReadError::InvalidRequest)?)
            .is_none()
    {
        return Err(ReadError::InvalidRequest);
    }
    Ok(())
}

fn matches_components(path: &str, components: &[Segment], count: usize, prefix: &str) -> bool {
    let mut parts = prefix.split('/').filter(|part| !part.is_empty());
    for segment in components.iter().take(count) {
        if parts.next() != Some(component(path, *segment)) {
            return false;
        }
    }
    parts.next().is_none()
}

fn object_path_match(path: &str, relative: &[Segment], object_path: &str) -> ObjectPathMatch {
    let mut object_parts = object_path.split('/');
    for segment in relative {
        if object_parts.next() != Some(component(path, *segment)) {
            return ObjectPathMatch::Other;
        }
    }
    if object_parts.next().is_none() {
        ObjectPathMatch::Exact
    } else {
        ObjectPathMatch::DirectoryPrefix
    }
}

fn classify_object_entries<'a>(
    node: u16,
    path: &str,
    relative: &[Segment],
    entries: impl IntoIterator<Item = Result<(u16, &'a str), ReadError>>,
) -> Result<PathNode, ReadError> {
    let mut exact = None;
    let mut has_child = false;
    for entry in entries {
        let (object_index, object_path) = entry?;
        match object_path_match(path, relative, object_path) {
            ObjectPathMatch::Exact => {
                if exact.replace(object_index).is_some() {
                    return Err(ReadError::Input);
                }
            }
            ObjectPathMatch::DirectoryPrefix => has_child = true,
            ObjectPathMatch::Other => {}
        }
    }
    if let Some(object_index) = exact {
        Ok(PathNode::File { node, object_index })
    } else if has_child {
        Ok(PathNode::Directory)
    } else {
        Ok(PathNode::Missing)
    }
}

fn valid_mount_path(path: &str) -> bool {
    if path == "/app" {
        return true;
    }
    let Some(alias) = path.strip_prefix("/deps/") else {
        return false;
    };
    !alias.is_empty() && !alias.contains('/') && shared::native_action::valid_declaration_key(alias)
}

fn valid_object_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH_BYTES
        && !path.starts_with('/')
        && !path.as_bytes().contains(&0)
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

// The endpoint service is available only in the package-verified Native assembler. The resolver
// above stays independent of IPC and remains usable by the same-checker admission path.
#[cfg(all(feature = "package-verification", any(target_os = "scriptos", test)))]
mod service {
    use super::ReadError;
    use crate::assembly_runtime::RuntimeAssemblyOwner;
    use runtime_native::trap::{
        ControlBufferSnapshot, EndpointReceiveDelivery, IpcWaitResult, KernelCallError,
        KernelCallSuccess, TrapCall,
    };
    use shared::{
        kernel_abi::{
            AbsoluteDeadline, HandleType, KernelStatus, RawHandle,
            RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES,
        },
        namespace::{
            encode_response_move_descriptor, DescribeBindingReply, HandoffRequest,
            LaunchNodeRequest, NamespaceStatus, NodeObservation, ObserveNodeRequest, ReadRequest,
            ReportNodeReadyRequest, StopNodeRequest, RESPONSE_MOVE_DESCRIPTOR_BYTES,
        },
    };

    const PAGE_BYTES: usize = 4096;
    const ENVELOPE_OFFSET: usize = 0;
    const PATH_OFFSET: usize = 512;
    const RESPONSE_OFFSET: usize = 1024;
    const DESCRIPTOR_OFFSET: usize = 1536;
    const PATH_BYTES: usize = 480;
    const RESPONSE_BYTES: usize = 480;
    const _: () = assert!(ENVELOPE_OFFSET + RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES <= PATH_OFFSET);
    const _: () = assert!(PATH_OFFSET + PATH_BYTES <= RESPONSE_OFFSET);
    const _: () = assert!(RESPONSE_OFFSET + RESPONSE_BYTES <= DESCRIPTOR_OFFSET);
    const _: () = assert!(DESCRIPTOR_OFFSET + RESPONSE_MOVE_DESCRIPTOR_BYTES <= PAGE_BYTES);

    /// Stable, page-aligned storage for Receive copyout, path copyout and response snapshots.
    /// Keep one in static storage; allocating this on the Native stack would consume another page.
    #[repr(align(4096))]
    pub struct NamespaceResponsePage([u8; PAGE_BYTES]);

    impl NamespaceResponsePage {
        pub const fn new() -> Self {
            Self([0; PAGE_BYTES])
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum NamespaceServiceError {
        InvalidClient,
        Kernel(KernelCallError),
        InvalidResponse,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum NamespaceServiceProgress {
        Advanced,
        RequestComplete {
            status: NamespaceStatus,
            accepted_count: u64,
            eof: bool,
        },
        HandoffComplete {
            status: NamespaceStatus,
            started_epoch: Option<u64>,
        },
        NodeReadyComplete {
            status: NamespaceStatus,
            child_epoch: Option<u64>,
            sequence: Option<u64>,
        },
        NodeObserveComplete {
            status: NamespaceStatus,
            observation: Option<NodeObservation>,
            sequence: Option<u64>,
        },
        UserActionRequested,
        LaunchRequested {
            selector: u64,
            revision: u64,
            instance: u64,
            node_id: u32,
            deadline: AbsoluteDeadline,
        },
        LaunchComplete {
            operation: u64,
            started_epoch: u64,
        },
        StopRequested {
            selector: u64,
            revision: u64,
            instance: u64,
            node_id: u32,
            child_epoch: u64,
            deadline: AbsoluteDeadline,
        },
        StopComplete {
            d90_exit: u64,
            child_epoch: u64,
        },
    }

    fn read_loader_configuration(
        binding: Option<([u8; 32], usize, usize)>,
        offset: u64,
        output: &mut [u8],
        read: &mut impl FnMut(
            [u8; 32],
            usize,
            u64,
            &mut [u8],
        ) -> Result<(u64, usize), NamespaceServiceError>,
    ) -> Result<Option<(usize, bool)>, NamespaceServiceError> {
        let Some((object_id, object_length, payload_offset)) = binding else {
            return Ok(None);
        };
        let payload_length = object_length - payload_offset;
        if offset >= payload_length as u64 {
            return Ok(Some((0, true)));
        }
        let raw_offset = payload_offset as u64 + offset;
        let (total, copied) = read(object_id, object_length, raw_offset, output)?;
        if total != object_length as u64
            || copied != output.len().min(payload_length - offset as usize)
        {
            return Err(NamespaceServiceError::InvalidResponse);
        }
        Ok(Some((
            copied,
            offset + copied as u64 == payload_length as u64,
        )))
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Phase {
        Receive,
        WaitEndpoint,
        DescribeBinding,
        AwaitLaunch,
        AwaitStop,
        ReadUserBody,
        AwaitUserAction,
        CloseUserAttachments,
        ReadPath,
        SnapshotResponse,
        SnapshotDescriptor,
        Reply,
        CloseDescriptor,
    }

    /// One serial endpoint cursor. No heap allocation, MM, LA or registry state is owned here.
    /// Every uncertain trap freezes the exact call, page VA and current capabilities in place.
    pub struct NamespaceService {
        process_self: RawHandle,
        endpoint: RawHandle,
        page: &'static mut NamespaceResponsePage,
        phase: Phase,
        pending: Option<TrapCall>,
        uncertain: Option<NamespaceServiceError>,
        endpoint_sequence: u64,
        reply: RawHandle,
        received_call: RawHandle,
        path_buffer: RawHandle,
        namespace_borrow: RawHandle,
        response_buffer: RawHandle,
        descriptor_buffer: RawHandle,
        request: Option<ReadRequest>,
        handoff_request: Option<HandoffRequest>,
        handoff_epoch: Option<u64>,
        ready_request: Option<ReportNodeReadyRequest>,
        ready_result: Option<(u64, u64)>,
        observe_request: Option<ObserveNodeRequest>,
        observe_result: Option<(NodeObservation, u64)>,
        launch_request: Option<LaunchNodeRequest>,
        launch_result: Option<(u64, u64)>,
        stop_request: Option<StopNodeRequest>,
        stop_result: Option<(u64, u64)>,
        user_request: Option<shared::namespace::user_actions::Request>,
        user_origin: Option<shared::kernel_abi::ReceivedCallerIdentity>,
        user_controller: Option<crate::assembly_runtime::UserActionController>,
        user_body: [u8; shared::namespace::user_actions::BODY_MAX],
        user_read: usize,
        user_result: [u64; 2],
        user_moves: [RawHandle; 4],
        selector: u64,
        revision: u64,
        instance: u64,
        status: NamespaceStatus,
        accepted_count: u64,
        eof: bool,
    }

    impl NamespaceService {
        pub fn new(
            process_self: RawHandle,
            endpoint: RawHandle,
            page: &'static mut NamespaceResponsePage,
        ) -> Result<Self, NamespaceServiceError> {
            if process_self
                .decode()
                .is_none_or(|parts| parts.kind != HandleType::Process)
                || endpoint
                    .decode()
                    .is_none_or(|parts| parts.kind != HandleType::Endpoint)
            {
                return Err(NamespaceServiceError::InvalidClient);
            }
            Ok(Self {
                process_self,
                endpoint,
                page,
                phase: Phase::Receive,
                pending: None,
                uncertain: None,
                endpoint_sequence: 0,
                reply: RawHandle::INVALID,
                received_call: RawHandle::INVALID,
                path_buffer: RawHandle::INVALID,
                namespace_borrow: RawHandle::INVALID,
                response_buffer: RawHandle::INVALID,
                descriptor_buffer: RawHandle::INVALID,
                request: None,
                handoff_request: None,
                handoff_epoch: None,
                ready_request: None,
                ready_result: None,
                observe_request: None,
                observe_result: None,
                launch_request: None,
                launch_result: None,
                stop_request: None,
                stop_result: None,
                user_request: None,
                user_origin: None,
                user_controller: None,
                user_body: [0; shared::namespace::user_actions::BODY_MAX],
                user_read: 0,
                user_result: [0; 2],
                user_moves: [RawHandle::INVALID; 4],
                selector: 0,
                revision: 0,
                instance: 0,
                status: NamespaceStatus::InvalidRequest,
                accepted_count: 0,
                eof: false,
            })
        }

        /// Only these request boundaries release all Namespace request/result custody. Completion
        /// consumption waits here; the selected configuration's synchronous RawStore range read
        /// uses a disjoint owner window during ReadPath and must finish before Reply.
        pub fn is_idle(&self) -> bool {
            matches!(self.phase, Phase::Receive | Phase::WaitEndpoint)
                && self.pending.is_none()
                && self.uncertain.is_none()
                && self.request.is_none()
                && self.handoff_request.is_none()
                && self.handoff_epoch.is_none()
                && self.ready_request.is_none()
                && self.ready_result.is_none()
                && self.observe_request.is_none()
                && self.observe_result.is_none()
                && self.launch_request.is_none()
                && self.launch_result.is_none()
                && self.stop_request.is_none()
                && self.stop_result.is_none()
                && self.user_request.is_none()
                && [
                    self.reply,
                    self.received_call,
                    self.path_buffer,
                    self.namespace_borrow,
                    self.response_buffer,
                    self.descriptor_buffer,
                ]
                .iter()
                .all(|handle| *handle == RawHandle::INVALID)
        }

        pub fn user_action_request(
            &self,
        ) -> Result<
            (
                shared::namespace::user_actions::Request,
                crate::assembly_runtime::UserActionController,
                &[u8],
            ),
            NamespaceServiceError,
        > {
            if self.phase != Phase::AwaitUserAction {
                return Err(NamespaceServiceError::InvalidClient);
            }
            Ok((
                self.user_request
                    .ok_or(NamespaceServiceError::InvalidClient)?,
                self.user_controller
                    .ok_or(NamespaceServiceError::InvalidClient)?,
                &self.user_body[..self.user_read],
            ))
        }
        /// Transfer actual delivered Move custody to the original launch continuation only.
        pub fn take_user_launch_handles(
            &mut self,
        ) -> Result<[RawHandle; 4], NamespaceServiceError> {
            if self.phase != Phase::AwaitUserAction
                || self
                    .user_request
                    .is_none_or(|r| r.operation() != shared::namespace::USER_LAUNCH)
                || self.user_moves.iter().any(|h| *h == RawHandle::INVALID)
            {
                return Err(NamespaceServiceError::InvalidClient);
            }
            Ok(core::mem::replace(
                &mut self.user_moves,
                [RawHandle::INVALID; 4],
            ))
        }
        pub fn finish_user_action(
            &mut self,
            status: NamespaceStatus,
            words: [u64; 2],
            bytes: &[u8],
        ) -> Result<(), NamespaceServiceError> {
            if self.phase != Phase::AwaitUserAction
                || self.pending.is_some()
                || self.uncertain.is_some()
                || bytes.len() > self.user_body.len()
                || (status != NamespaceStatus::Ok && (!bytes.is_empty() || words != [0; 2]))
            {
                return Err(NamespaceServiceError::InvalidClient);
            }
            self.status = status;
            self.user_result = words;
            self.accepted_count = bytes.len() as u64;
            self.user_body[..bytes.len()].copy_from_slice(bytes);
            self.phase = if self.user_moves.iter().any(|h| *h != RawHandle::INVALID) {
                Phase::CloseUserAttachments
            } else if bytes.is_empty() {
                Phase::Reply
            } else {
                Phase::SnapshotResponse
            };
            Ok(())
        }

        /// The original assembler calls this only after its retained LA/MM/PM transaction
        /// returned the exact PM Started result. Until then the original Reply stays pending.
        pub fn finish_launch(
            &mut self,
            operation: u64,
            started_epoch: u64,
        ) -> Result<(), NamespaceServiceError> {
            if self.phase != Phase::AwaitLaunch
                || self.launch_request.is_none()
                || self.launch_result.is_some()
                || operation == 0
                || started_epoch == 0
                || self.pending.is_some()
                || self.uncertain.is_some()
            {
                return Err(NamespaceServiceError::InvalidClient);
            }
            self.launch_result = Some((operation, started_epoch));
            self.status = NamespaceStatus::Ok;
            self.phase = Phase::Reply;
            Ok(())
        }

        /// PM's canonical TargetFailed terminal has already released the Start authority;
        /// reply with no Started epoch so the loader can block dependents.
        pub fn reject_launch(&mut self) -> Result<(), NamespaceServiceError> {
            if self.phase != Phase::AwaitLaunch
                || self.launch_request.is_none()
                || self.pending.is_some()
                || self.uncertain.is_some()
            {
                return Err(NamespaceServiceError::InvalidClient);
            }
            self.status = NamespaceStatus::Unavailable;
            self.phase = Phase::Reply;
            Ok(())
        }

        pub fn finish_stop(
            &mut self,
            d90_exit: u64,
            child_epoch: u64,
        ) -> Result<(), NamespaceServiceError> {
            if self.phase != Phase::AwaitStop
                || self
                    .stop_request
                    .is_none_or(|request| request.child_epoch() != child_epoch)
                || self.stop_result.is_some()
                || d90_exit == 0
                || self.pending.is_some()
                || self.uncertain.is_some()
            {
                return Err(NamespaceServiceError::InvalidClient);
            }
            self.stop_result = Some((d90_exit, child_epoch));
            self.status = NamespaceStatus::Ok;
            self.phase = Phase::Reply;
            Ok(())
        }

        pub fn reject_stop(&mut self) -> Result<(), NamespaceServiceError> {
            if self.phase != Phase::AwaitStop
                || self.stop_request.is_none()
                || self.pending.is_some()
                || self.uncertain.is_some()
            {
                return Err(NamespaceServiceError::InvalidClient);
            }
            self.status = NamespaceStatus::Unavailable;
            self.phase = Phase::Reply;
            Ok(())
        }

        /// Advance one known step. `receive_deadline` bounds only idle Receive/Wait; the exact
        /// request deadline is taken from its received envelope for ReadControl and both Snapshots.
        #[cfg(target_os = "scriptos")]
        pub fn step(
            &mut self,
            owner: &mut RuntimeAssemblyOwner,
            receive_deadline: AbsoluteDeadline,
            read_configuration: &mut impl FnMut(
                RawHandle,
                AbsoluteDeadline,
                [u8; 32],
                usize,
                u64,
                &mut [u8],
            )
                -> Result<(u64, usize), NamespaceServiceError>,
        ) -> Result<NamespaceServiceProgress, NamespaceServiceError> {
            self.step_with(
                owner,
                receive_deadline,
                read_configuration,
                &mut |call| unsafe { runtime_native::trap::invoke(call) },
            )
        }

        fn step_with(
            &mut self,
            owner: &mut RuntimeAssemblyOwner,
            receive_deadline: AbsoluteDeadline,
            read_configuration: &mut impl FnMut(
                RawHandle,
                AbsoluteDeadline,
                [u8; 32],
                usize,
                u64,
                &mut [u8],
            )
                -> Result<(u64, usize), NamespaceServiceError>,
            execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
        ) -> Result<NamespaceServiceProgress, NamespaceServiceError> {
            if let Some(error) = self.uncertain {
                return Err(error);
            }
            let call = match self.pending {
                Some(call) => call,
                None => self.make_call(receive_deadline)?,
            };
            match execute(call) {
                Ok(success) => {
                    self.pending = None;
                    match self.advance(success, owner, read_configuration) {
                        Ok(progress) => Ok(progress),
                        Err(error) => {
                            self.pending = Some(call);
                            self.uncertain = Some(error);
                            Err(error)
                        }
                    }
                }
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
                    if self.phase == Phase::Receive =>
                {
                    self.pending = None;
                    self.phase = Phase::WaitEndpoint;
                    Ok(NamespaceServiceProgress::Advanced)
                }
                Err(KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                )) if matches!(self.phase, Phase::Receive | Phase::WaitEndpoint) => {
                    self.pending = None;
                    self.phase = Phase::Receive;
                    Ok(NamespaceServiceProgress::Advanced)
                }
                Err(error) => {
                    let error = NamespaceServiceError::Kernel(error);
                    self.pending = Some(call);
                    self.uncertain = Some(error);
                    Err(error)
                }
            }
        }

        fn make_call(
            &mut self,
            receive_deadline: AbsoluteDeadline,
        ) -> Result<TrapCall, NamespaceServiceError> {
            let call = match self.phase {
                Phase::Receive => TrapCall::endpoint_receive(
                    self.endpoint,
                    self.page.0[ENVELOPE_OFFSET..].as_mut_ptr() as usize as u64,
                    RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64,
                    receive_deadline,
                ),
                Phase::WaitEndpoint => TrapCall::wait_endpoint_request(
                    self.endpoint,
                    self.endpoint_sequence,
                    receive_deadline,
                ),
                Phase::DescribeBinding => {
                    TrapCall::namespace_describe_binding(self.namespace_borrow, self.received_call)
                }
                Phase::AwaitLaunch | Phase::AwaitStop | Phase::AwaitUserAction => {
                    return Err(NamespaceServiceError::InvalidClient)
                }
                Phase::CloseUserAttachments => TrapCall::close_initial_handle(
                    *self
                        .user_moves
                        .iter()
                        .find(|h| **h != RawHandle::INVALID)
                        .ok_or(NamespaceServiceError::InvalidClient)?,
                ),
                Phase::ReadUserBody => {
                    let request = self
                        .user_request
                        .ok_or(NamespaceServiceError::InvalidClient)?;
                    let count =
                        (request.inline_words()[0] as usize - self.user_read).min(PATH_BYTES);
                    TrapCall::read_buffer_control(
                        self.path_buffer,
                        self.page.0[PATH_OFFSET..].as_mut_ptr() as u64,
                        self.user_read as u64,
                        count,
                        request.deadline(),
                    )
                }
                Phase::ReadPath => {
                    let request = self.request.ok_or(NamespaceServiceError::InvalidClient)?;
                    TrapCall::read_buffer_control(
                        self.path_buffer,
                        self.page.0[PATH_OFFSET..].as_mut_ptr() as usize as u64,
                        0,
                        request.path_length() as usize,
                        request.deadline(),
                    )
                }
                Phase::SnapshotResponse => {
                    let count = usize::try_from(self.accepted_count)
                        .map_err(|_| NamespaceServiceError::InvalidResponse)?;
                    let deadline = self
                        .request
                        .map(ReadRequest::deadline)
                        .or_else(|| self.handoff_request.map(HandoffRequest::deadline))
                        .or_else(|| self.user_request.map(|r| r.deadline()))
                        .ok_or(NamespaceServiceError::InvalidClient)?;
                    TrapCall::snapshot_control_buffer(
                        self.process_self,
                        if self.user_request.is_some() {
                            self.user_body.as_ptr() as u64
                        } else {
                            self.page.0[RESPONSE_OFFSET..].as_ptr() as u64
                        },
                        count as u64,
                        deadline,
                    )
                }
                Phase::SnapshotDescriptor => {
                    let deadline = self
                        .user_request
                        .map(|r| r.deadline())
                        .or_else(|| self.request.map(ReadRequest::deadline))
                        .ok_or(NamespaceServiceError::InvalidClient)?;
                    let descriptor =
                        encode_response_move_descriptor(self.response_buffer, deadline)
                            .ok_or(NamespaceServiceError::InvalidResponse)?;
                    self.page.0
                        [DESCRIPTOR_OFFSET..DESCRIPTOR_OFFSET + RESPONSE_MOVE_DESCRIPTOR_BYTES]
                        .copy_from_slice(&descriptor);
                    TrapCall::snapshot_control_buffer(
                        self.process_self,
                        self.page.0[DESCRIPTOR_OFFSET..].as_mut_ptr() as usize as u64,
                        RESPONSE_MOVE_DESCRIPTOR_BYTES as u64,
                        deadline,
                    )
                }
                Phase::Reply => {
                    let descriptor = if self.accepted_count == 0 {
                        RawHandle::INVALID
                    } else {
                        self.descriptor_buffer
                    };
                    let inline = if self.user_request.is_some() {
                        self.user_result
                    } else if self.launch_request.is_some() {
                        self.launch_result
                            .map_or([0, 0], |(operation, epoch)| [operation, epoch])
                    } else if self.stop_request.is_some() {
                        self.stop_result
                            .map_or([0, 0], |(exit, epoch)| [exit, epoch])
                    } else if self.handoff_request.is_some() {
                        [self.handoff_epoch.unwrap_or(0), 0]
                    } else if self.ready_request.is_some() {
                        self.ready_result
                            .map_or([0, 0], |(epoch, sequence)| [epoch, sequence])
                    } else if self.observe_request.is_some() {
                        self.observe_result
                            .map_or([0, 0], |(kind, sequence)| [kind as u64, sequence])
                    } else {
                        [self.accepted_count, if self.eof { 1 } else { 0 }]
                    };
                    TrapCall::reply_commit(
                        self.reply,
                        self.status as u32,
                        inline,
                        descriptor,
                        u8::from(self.accepted_count != 0),
                    )
                }
                Phase::CloseDescriptor => TrapCall::close_control_buffer(self.descriptor_buffer),
            }
            .map_err(|status| NamespaceServiceError::Kernel(KernelCallError::Kernel(status)))?;
            self.pending = Some(call);
            Ok(call)
        }

        fn advance(
            &mut self,
            success: KernelCallSuccess,
            owner: &mut RuntimeAssemblyOwner,
            read_configuration: &mut impl FnMut(
                RawHandle,
                AbsoluteDeadline,
                [u8; 32],
                usize,
                u64,
                &mut [u8],
            )
                -> Result<(u64, usize), NamespaceServiceError>,
        ) -> Result<NamespaceServiceProgress, NamespaceServiceError> {
            match self.phase {
                Phase::Receive => {
                    let delivery = EndpointReceiveDelivery::from_call_success(success)
                        .map_err(NamespaceServiceError::Kernel)?;
                    let reply = delivery
                        .reply()
                        .ok_or(NamespaceServiceError::InvalidResponse)?;
                    let envelope_bytes = delivery.envelope_bytes();
                    let envelope = shared::kernel_abi::ReceivedInvocationEnvelope::decode(
                        &self.page.0[ENVELOPE_OFFSET..ENVELOPE_OFFSET + envelope_bytes],
                    );
                    self.reply = reply;
                    let Ok(envelope) = envelope else {
                        self.status = NamespaceStatus::InvalidRequest;
                        self.accepted_count = 0;
                        self.eof = false;
                        self.phase = Phase::Reply;
                        return Ok(NamespaceServiceProgress::Advanced);
                    };
                    if matches!(
                        envelope.operation,
                        shared::namespace::USER_LOOKUP
                            | shared::namespace::USER_LAUNCH
                            | shared::namespace::USER_OBSERVE
                            | shared::namespace::USER_STOP
                    ) {
                        let request =
                            shared::namespace::user_actions::Request::from_envelope(&envelope)
                                .map_err(|_| NamespaceServiceError::InvalidResponse)?;
                        self.received_call = RawHandle::new(
                            envelope.call_slot,
                            envelope.call_generation,
                            HandleType::Invocation,
                        )
                        .ok_or(NamespaceServiceError::InvalidResponse)?;
                        self.namespace_borrow = request.namespace();
                        self.user_origin = Some(envelope.origin);
                        self.user_request = Some(request);
                        self.user_read = 0;
                        self.user_result = [0; 2];
                        self.status = NamespaceStatus::Unavailable;
                        if matches!(
                            request.operation(),
                            shared::namespace::USER_LOOKUP | shared::namespace::USER_LAUNCH
                        ) {
                            self.path_buffer = request.attachment(1);
                        }
                        if request.operation() == shared::namespace::USER_LAUNCH {
                            self.user_moves = core::array::from_fn(|i| request.attachment(i + 2));
                        }
                        self.phase = Phase::DescribeBinding;
                        return Ok(NamespaceServiceProgress::Advanced);
                    }
                    let (read, handoff, launch, stop, ready, observe) = match envelope.operation {
                        shared::namespace::READ => (
                            ReadRequest::from_envelope(&envelope).ok(),
                            None,
                            None,
                            None,
                            None,
                            None,
                        ),
                        shared::namespace::REPORT_HANDOFF => (
                            None,
                            HandoffRequest::from_envelope(&envelope).ok(),
                            None,
                            None,
                            None,
                            None,
                        ),
                        shared::namespace::LAUNCH_NODE => (
                            None,
                            None,
                            LaunchNodeRequest::from_envelope(&envelope).ok(),
                            None,
                            None,
                            None,
                        ),
                        shared::namespace::STOP_NODE => (
                            None,
                            None,
                            None,
                            StopNodeRequest::from_envelope(&envelope).ok(),
                            None,
                            None,
                        ),
                        shared::namespace::REPORT_NODE_READY => (
                            None,
                            None,
                            None,
                            None,
                            ReportNodeReadyRequest::from_envelope(&envelope).ok(),
                            None,
                        ),
                        shared::namespace::OBSERVE_NODE => (
                            None,
                            None,
                            None,
                            None,
                            None,
                            ObserveNodeRequest::from_envelope(&envelope).ok(),
                        ),
                        _ => (None, None, None, None, None, None),
                    };
                    if read.is_none()
                        && handoff.is_none()
                        && launch.is_none()
                        && stop.is_none()
                        && ready.is_none()
                        && observe.is_none()
                    {
                        self.status = NamespaceStatus::InvalidRequest;
                        self.accepted_count = 0;
                        self.eof = false;
                        self.phase = Phase::Reply;
                        return Ok(NamespaceServiceProgress::Advanced);
                    }
                    let received_call = RawHandle::new(
                        envelope.call_slot,
                        envelope.call_generation,
                        HandleType::Invocation,
                    )
                    .ok_or(NamespaceServiceError::InvalidResponse)?;
                    self.received_call = received_call;
                    self.path_buffer = read.map_or(RawHandle::INVALID, ReadRequest::path_buffer);
                    self.namespace_borrow = read
                        .map(ReadRequest::namespace)
                        .or_else(|| handoff.map(HandoffRequest::namespace))
                        .or_else(|| launch.map(LaunchNodeRequest::namespace))
                        .or_else(|| stop.map(StopNodeRequest::namespace))
                        .or_else(|| ready.map(ReportNodeReadyRequest::namespace))
                        .or_else(|| observe.map(ObserveNodeRequest::namespace))
                        .ok_or(NamespaceServiceError::InvalidResponse)?;
                    self.request = read;
                    self.handoff_request = handoff;
                    self.ready_request = ready;
                    self.ready_result = None;
                    self.observe_request = observe;
                    self.observe_result = None;
                    self.launch_request = launch;
                    self.launch_result = None;
                    self.stop_request = stop;
                    self.stop_result = None;
                    self.status = NamespaceStatus::Unavailable;
                    self.accepted_count = 0;
                    self.eof = false;
                    self.phase = Phase::DescribeBinding;
                }
                Phase::WaitEndpoint => {
                    let observed = IpcWaitResult::from_endpoint_call_success(success)
                        .map_err(NamespaceServiceError::Kernel)?;
                    self.endpoint_sequence = observed.readiness_sequence();
                    self.phase = Phase::Receive;
                }
                Phase::DescribeBinding => {
                    let binding = DescribeBindingReply::from_result_words(success.words)
                        .map_err(|_| NamespaceServiceError::InvalidResponse)?;
                    self.selector = binding.selector();
                    self.revision = binding.assembly_revision();
                    self.instance = binding.package_instance();
                    if let Some(request) = self.user_request {
                        let controller = crate::assembly_runtime::UserActionController {
                            selector: self.selector,
                            revision: self.revision,
                            instance: self.instance,
                            origin: self
                                .user_origin
                                .ok_or(NamespaceServiceError::InvalidResponse)?,
                        };
                        self.user_controller = Some(controller);
                        if owner.user_controller(controller).is_err() {
                            self.phase = Phase::AwaitUserAction;
                            self.finish_user_action(NamespaceStatus::InvalidRequest, [0; 2], &[])?;
                        } else if matches!(
                            request.operation(),
                            shared::namespace::USER_LOOKUP | shared::namespace::USER_LAUNCH
                        ) {
                            self.phase = Phase::ReadUserBody;
                        } else {
                            self.phase = Phase::AwaitUserAction;
                            return Ok(NamespaceServiceProgress::UserActionRequested);
                        }
                    } else if self.handoff_request.is_some() {
                        match owner.record_loader_handoff(
                            self.selector,
                            self.revision,
                            self.instance,
                        ) {
                            Ok(epoch) => {
                                self.handoff_epoch = Some(epoch);
                                self.status = NamespaceStatus::Ok;
                            }
                            Err(_) => self.status = NamespaceStatus::InvalidRequest,
                        }
                        self.phase = Phase::Reply;
                    } else if self.ready_request.is_some() {
                        match owner.record_loader_node_ready(
                            self.selector,
                            self.revision,
                            self.instance,
                        ) {
                            Ok(result) => {
                                self.ready_result = Some(result);
                                self.status = NamespaceStatus::Ok;
                            }
                            Err(_) => self.status = NamespaceStatus::InvalidRequest,
                        }
                        self.phase = Phase::Reply;
                    } else if let Some(request) = self.observe_request {
                        match owner.observe_loader_node(
                            self.selector,
                            self.revision,
                            self.instance,
                            request.node_id(),
                            request.child_epoch(),
                        ) {
                            Ok(Some(result)) => {
                                self.observe_result = Some(result);
                                self.status = NamespaceStatus::Ok;
                            }
                            Ok(None) => self.status = NamespaceStatus::Unavailable,
                            Err(_) => self.status = NamespaceStatus::InvalidRequest,
                        }
                        self.phase = Phase::Reply;
                    } else if let Some(request) = self.launch_request {
                        if owner
                            .selected_loader_node_target(
                                self.selector,
                                self.revision,
                                self.instance,
                                request.node_id(),
                            )
                            .is_err()
                        {
                            self.status = NamespaceStatus::InvalidRequest;
                            self.phase = Phase::Reply;
                        } else {
                            self.phase = Phase::AwaitLaunch;
                            return Ok(NamespaceServiceProgress::LaunchRequested {
                                selector: self.selector,
                                revision: self.revision,
                                instance: self.instance,
                                node_id: request.node_id(),
                                deadline: request.deadline(),
                            });
                        }
                    } else if let Some(request) = self.stop_request {
                        if owner
                            .selected_loader_node_stop_target(
                                self.selector,
                                self.revision,
                                self.instance,
                                request.node_id(),
                                request.child_epoch(),
                            )
                            .is_err()
                        {
                            self.status = NamespaceStatus::InvalidRequest;
                            self.phase = Phase::Reply;
                        } else {
                            self.phase = Phase::AwaitStop;
                            return Ok(NamespaceServiceProgress::StopRequested {
                                selector: self.selector,
                                revision: self.revision,
                                instance: self.instance,
                                node_id: request.node_id(),
                                child_epoch: request.child_epoch(),
                                deadline: request.deadline(),
                            });
                        }
                    } else {
                        self.phase = Phase::ReadPath;
                    }
                }
                Phase::AwaitLaunch | Phase::AwaitStop | Phase::AwaitUserAction => {
                    return Err(NamespaceServiceError::InvalidClient)
                }
                Phase::CloseUserAttachments => {
                    success
                        .expect_empty()
                        .map_err(NamespaceServiceError::Kernel)?;
                    *self
                        .user_moves
                        .iter_mut()
                        .find(|h| **h != RawHandle::INVALID)
                        .ok_or(NamespaceServiceError::InvalidClient)? = RawHandle::INVALID;
                    if self.user_moves.iter().all(|h| *h == RawHandle::INVALID) {
                        self.phase = Phase::Reply;
                    }
                }
                Phase::ReadUserBody => {
                    let request = self
                        .user_request
                        .ok_or(NamespaceServiceError::InvalidClient)?;
                    let total = request.inline_words()[0] as usize;
                    let count = (total - self.user_read).min(PATH_BYTES);
                    success
                        .expect_buffer_control_read(count)
                        .map_err(NamespaceServiceError::Kernel)?;
                    self.user_body[self.user_read..self.user_read + count]
                        .copy_from_slice(&self.page.0[PATH_OFFSET..PATH_OFFSET + count]);
                    self.user_read += count;
                    if self.user_read == total {
                        self.phase = Phase::AwaitUserAction;
                        return Ok(NamespaceServiceProgress::UserActionRequested);
                    }
                }
                Phase::ReadPath => {
                    let request = self.request.ok_or(NamespaceServiceError::InvalidClient)?;
                    let (selector, revision, instance) = self
                        .described_binding()
                        .ok_or(NamespaceServiceError::InvalidResponse)?;
                    success
                        .expect_buffer_control_read(request.path_length() as usize)
                        .map_err(NamespaceServiceError::Kernel)?;
                    let path_length = request.path_length() as usize;
                    let path_bytes = &self.page.0[PATH_OFFSET..PATH_OFFSET + path_length];
                    let result = if path_bytes.contains(&0) {
                        Err(ReadError::InvalidRequest)
                    } else if let Ok(path) = core::str::from_utf8(path_bytes) {
                        if path == shared::namespace::LOADER_CONFIGURATION_PATH {
                            let binding =
                                owner.namespace_configuration_object(selector, revision, instance);
                            let count = request.count() as usize;
                            let output = &mut self.page.0[RESPONSE_OFFSET..RESPONSE_OFFSET + count];
                            let reply = self.reply;
                            read_loader_configuration(
                                binding,
                                request.offset(),
                                output,
                                &mut |id, length, offset, destination| {
                                    read_configuration(
                                        reply,
                                        request.deadline(),
                                        id,
                                        length,
                                        offset,
                                        destination,
                                    )
                                },
                            )?
                            .ok_or(ReadError::NotVisible)
                        } else {
                            owner
                                .read_namespace_content(
                                    revision,
                                    instance,
                                    path,
                                    request.offset(),
                                    request.count() as usize,
                                )
                                .map(|(bytes, eof)| {
                                    self.page.0[RESPONSE_OFFSET..RESPONSE_OFFSET + bytes.len()]
                                        .copy_from_slice(bytes);
                                    (bytes.len(), eof)
                                })
                        }
                    } else {
                        Err(ReadError::InvalidRequest)
                    };
                    match result {
                        Ok((accepted, eof)) => {
                            self.status = NamespaceStatus::Ok;
                            self.accepted_count = accepted as u64;
                            self.eof = eof;
                            self.phase = if accepted == 0 {
                                Phase::Reply
                            } else {
                                Phase::SnapshotResponse
                            };
                        }
                        Err(error) => {
                            self.status = match error {
                                ReadError::InvalidRequest => NamespaceStatus::InvalidRequest,
                                ReadError::NotVisible => NamespaceStatus::NotVisible,
                                ReadError::Input | ReadError::Capacity => {
                                    NamespaceStatus::Unavailable
                                }
                            };
                            self.accepted_count = 0;
                            self.eof = false;
                            self.phase = Phase::Reply;
                        }
                    }
                }
                Phase::SnapshotResponse => {
                    let snapshot =
                        ControlBufferSnapshot::from_call_success(success, self.accepted_count)
                            .map_err(NamespaceServiceError::Kernel)?;
                    self.response_buffer = snapshot.handle();
                    self.phase = Phase::SnapshotDescriptor;
                }
                Phase::SnapshotDescriptor => {
                    let snapshot = ControlBufferSnapshot::from_call_success(
                        success,
                        RESPONSE_MOVE_DESCRIPTOR_BYTES as u64,
                    )
                    .map_err(NamespaceServiceError::Kernel)?;
                    self.descriptor_buffer = snapshot.handle();
                    self.phase = Phase::Reply;
                }
                Phase::Reply => {
                    success
                        .expect_empty()
                        .map_err(NamespaceServiceError::Kernel)?;
                    // Reply terminal preterminal cleanup releases the exact request BorrowScope,
                    // and terminal commit consumes/closes Reply. Do not Close these stale local
                    // observations or infer cleanup from expiry; only the known terminal permits
                    // forgetting them here.
                    self.reply = RawHandle::INVALID;
                    self.received_call = RawHandle::INVALID;
                    self.path_buffer = RawHandle::INVALID;
                    self.namespace_borrow = RawHandle::INVALID;
                    self.response_buffer = RawHandle::INVALID; // moved to the caller
                    self.request = None;
                    if self.descriptor_buffer.decode().is_some() {
                        self.phase = Phase::CloseDescriptor;
                    } else {
                        return self.complete_request();
                    }
                }
                Phase::CloseDescriptor => {
                    success
                        .expect_empty()
                        .map_err(NamespaceServiceError::Kernel)?;
                    self.descriptor_buffer = RawHandle::INVALID;
                    return self.complete_request();
                }
            }
            Ok(NamespaceServiceProgress::Advanced)
        }

        fn described_binding(&self) -> Option<(u64, u64, u64)> {
            (self.selector != 0 && self.revision != 0 && self.instance != 0).then_some((
                self.selector,
                self.revision,
                self.instance,
            ))
        }

        fn complete_request(&mut self) -> Result<NamespaceServiceProgress, NamespaceServiceError> {
            let progress = if self.launch_request.is_some() && self.status == NamespaceStatus::Ok {
                let (operation, started_epoch) = self
                    .launch_result
                    .ok_or(NamespaceServiceError::InvalidResponse)?;
                NamespaceServiceProgress::LaunchComplete {
                    operation,
                    started_epoch,
                }
            } else if self.stop_request.is_some() && self.status == NamespaceStatus::Ok {
                let (d90_exit, child_epoch) = self
                    .stop_result
                    .ok_or(NamespaceServiceError::InvalidResponse)?;
                NamespaceServiceProgress::StopComplete {
                    d90_exit,
                    child_epoch,
                }
            } else if self.handoff_request.is_some() {
                NamespaceServiceProgress::HandoffComplete {
                    status: self.status,
                    started_epoch: self.handoff_epoch,
                }
            } else if self.ready_request.is_some() {
                NamespaceServiceProgress::NodeReadyComplete {
                    status: self.status,
                    child_epoch: self.ready_result.map(|(epoch, _)| epoch),
                    sequence: self.ready_result.map(|(_, sequence)| sequence),
                }
            } else if self.observe_request.is_some() {
                NamespaceServiceProgress::NodeObserveComplete {
                    status: self.status,
                    observation: self.observe_result.map(|(kind, _)| kind),
                    sequence: self.observe_result.map(|(_, sequence)| sequence),
                }
            } else {
                NamespaceServiceProgress::RequestComplete {
                    status: self.status,
                    accepted_count: self.accepted_count,
                    eof: self.eof,
                }
            };
            self.phase = Phase::Receive;
            self.request = None;
            self.handoff_request = None;
            self.handoff_epoch = None;
            self.ready_request = None;
            self.ready_result = None;
            self.observe_request = None;
            self.observe_result = None;
            self.launch_request = None;
            self.launch_result = None;
            self.stop_request = None;
            self.stop_result = None;
            self.user_request = None;
            self.user_origin = None;
            self.user_controller = None;
            self.user_read = 0;
            self.user_result = [0; 2];
            self.user_body.fill(0);
            self.received_call = RawHandle::INVALID;
            self.revision = 0;
            self.instance = 0;
            self.selector = 0;
            self.accepted_count = 0;
            self.eof = false;
            Ok(progress)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use core::cell::Cell;

        #[test]
        fn target_failed_launch_replies_empty_without_started_epoch() {
            let process = RawHandle::new(10, 3, HandleType::Process).unwrap();
            let endpoint = RawHandle::new(11, 3, HandleType::Endpoint).unwrap();
            let namespace = RawHandle::new(12, 3, HandleType::Namespace).unwrap();
            let reply = RawHandle::new(13, 3, HandleType::Reply).unwrap();
            let deadline = AbsoluteDeadline::new(500, 9);
            let page =
                alloc::boxed::Box::leak(alloc::boxed::Box::new(NamespaceResponsePage::new()));
            let mut service = NamespaceService::new(process, endpoint, page).unwrap();
            assert_eq!(
                service.reject_launch(),
                Err(NamespaceServiceError::InvalidClient)
            );
            service.phase = Phase::AwaitLaunch;
            service.reply = reply;
            service.launch_request = LaunchNodeRequest::new(7, namespace, deadline);
            service.reject_launch().unwrap();
            assert_eq!(
                service.make_call(deadline).unwrap(),
                TrapCall::reply_commit(
                    reply,
                    NamespaceStatus::Unavailable as u32,
                    [0, 0],
                    RawHandle::INVALID,
                    0
                )
                .unwrap()
            );
        }

        #[test]
        fn node_ready_reply_carries_owner_epoch_and_sequence_only() {
            let process = RawHandle::new(10, 3, HandleType::Process).unwrap();
            let endpoint = RawHandle::new(11, 3, HandleType::Endpoint).unwrap();
            let namespace = RawHandle::new(12, 3, HandleType::Namespace).unwrap();
            let reply = RawHandle::new(13, 3, HandleType::Reply).unwrap();
            let deadline = AbsoluteDeadline::new(500, 9);
            let page =
                alloc::boxed::Box::leak(alloc::boxed::Box::new(NamespaceResponsePage::new()));
            let mut service = NamespaceService::new(process, endpoint, page).unwrap();
            service.phase = Phase::Reply;
            service.reply = reply;
            service.ready_request = ReportNodeReadyRequest::new(namespace, deadline);
            service.ready_result = Some((42, 1));
            service.status = NamespaceStatus::Ok;
            assert_eq!(
                service.make_call(deadline).unwrap(),
                TrapCall::reply_commit(
                    reply,
                    NamespaceStatus::Ok as u32,
                    [42, 1],
                    RawHandle::INVALID,
                    0
                )
                .unwrap()
            );

            let page =
                alloc::boxed::Box::leak(alloc::boxed::Box::new(NamespaceResponsePage::new()));
            let mut service = NamespaceService::new(process, endpoint, page).unwrap();
            service.phase = Phase::Reply;
            service.reply = reply;
            service.ready_request = ReportNodeReadyRequest::new(namespace, deadline);
            service.status = NamespaceStatus::InvalidRequest;
            assert_eq!(
                service.make_call(deadline).unwrap(),
                TrapCall::reply_commit(
                    reply,
                    NamespaceStatus::InvalidRequest as u32,
                    [0, 0],
                    RawHandle::INVALID,
                    0
                )
                .unwrap()
            );
        }

        #[test]
        fn node_observe_reply_is_typed_and_pending_is_empty() {
            let process = RawHandle::new(10, 3, HandleType::Process).unwrap();
            let endpoint = RawHandle::new(11, 3, HandleType::Endpoint).unwrap();
            let namespace = RawHandle::new(12, 3, HandleType::Namespace).unwrap();
            let reply = RawHandle::new(13, 3, HandleType::Reply).unwrap();
            let deadline = AbsoluteDeadline::new(500, 9);
            let page =
                alloc::boxed::Box::leak(alloc::boxed::Box::new(NamespaceResponsePage::new()));
            let mut service = NamespaceService::new(process, endpoint, page).unwrap();
            service.phase = Phase::Reply;
            service.reply = reply;
            service.observe_request = ObserveNodeRequest::new(7, 42, namespace, deadline);
            service.observe_result = Some((NodeObservation::Ready, 1));
            service.status = NamespaceStatus::Ok;
            assert_eq!(
                service.make_call(deadline).unwrap(),
                TrapCall::reply_commit(
                    reply,
                    NamespaceStatus::Ok as u32,
                    [NodeObservation::Ready as u64, 1],
                    RawHandle::INVALID,
                    0
                )
                .unwrap()
            );

            let page =
                alloc::boxed::Box::leak(alloc::boxed::Box::new(NamespaceResponsePage::new()));
            let mut service = NamespaceService::new(process, endpoint, page).unwrap();
            service.phase = Phase::Reply;
            service.reply = reply;
            service.observe_request = ObserveNodeRequest::new(7, 42, namespace, deadline);
            service.status = NamespaceStatus::Unavailable;
            assert_eq!(
                service.make_call(deadline).unwrap(),
                TrapCall::reply_commit(
                    reply,
                    NamespaceStatus::Unavailable as u32,
                    [0, 0],
                    RawHandle::INVALID,
                    0
                )
                .unwrap()
            );
        }

        #[test]
        fn stop_reply_keeps_exact_child_epoch_and_zeroes_failure() {
            let process = RawHandle::new(10, 3, HandleType::Process).unwrap();
            let endpoint = RawHandle::new(11, 3, HandleType::Endpoint).unwrap();
            let namespace = RawHandle::new(12, 3, HandleType::Namespace).unwrap();
            let reply = RawHandle::new(13, 3, HandleType::Reply).unwrap();
            let deadline = AbsoluteDeadline::new(500, 9);
            let page =
                alloc::boxed::Box::leak(alloc::boxed::Box::new(NamespaceResponsePage::new()));
            let mut service = NamespaceService::new(process, endpoint, page).unwrap();
            service.phase = Phase::AwaitStop;
            service.reply = reply;
            service.stop_request = StopNodeRequest::new(7, 8, namespace, deadline);
            assert_eq!(
                service.finish_stop(0xD90, 9),
                Err(NamespaceServiceError::InvalidClient)
            );
            service.finish_stop(0xD90, 8).unwrap();
            assert_eq!(
                service.make_call(deadline).unwrap(),
                TrapCall::reply_commit(
                    reply,
                    NamespaceStatus::Ok as u32,
                    [0xD90, 8],
                    RawHandle::INVALID,
                    0
                )
                .unwrap()
            );

            let page =
                alloc::boxed::Box::leak(alloc::boxed::Box::new(NamespaceResponsePage::new()));
            let mut service = NamespaceService::new(process, endpoint, page).unwrap();
            service.phase = Phase::AwaitStop;
            service.reply = reply;
            service.stop_request = StopNodeRequest::new(7, 8, namespace, deadline);
            service.reject_stop().unwrap();
            assert_eq!(
                service.make_call(deadline).unwrap(),
                TrapCall::reply_commit(
                    reply,
                    NamespaceStatus::Unavailable as u32,
                    [0, 0],
                    RawHandle::INVALID,
                    0
                )
                .unwrap()
            );
        }

        #[test]
        fn selected_configuration_range_requires_exact_binding_and_reply() {
            let id = [7; 32];
            let mut output = [0; 480];
            let calls = Cell::new(0);
            let mut read = |got_id, length, offset, bytes: &mut [u8]| {
                calls.set(calls.get() + 1);
                assert_eq!((got_id, length, offset, bytes.len()), (id, 792, 672, 480));
                bytes[..120].fill(0xa5);
                Ok((792, 120))
            };
            assert_eq!(
                read_loader_configuration(None, 480, &mut output, &mut read),
                Ok(None)
            );
            assert_eq!(calls.get(), 0);
            assert_eq!(
                read_loader_configuration(Some((id, 792, 192)), 480, &mut output, &mut read),
                Ok(Some((120, true)))
            );
            assert_eq!(calls.get(), 1);
            assert_eq!(&output[..120], &[0xa5; 120]);
            assert_eq!(
                read_loader_configuration(Some((id, 792, 192)), 601, &mut output, &mut read),
                Ok(Some((0, true)))
            );
            assert_eq!(calls.get(), 1);

            let mut wrong = |_: [u8; 32], _: usize, _: u64, _: &mut [u8]| Ok((791, 120));
            assert_eq!(
                read_loader_configuration(Some((id, 792, 192)), 480, &mut output, &mut wrong),
                Err(NamespaceServiceError::InvalidResponse),
            );
        }
    }
}

#[cfg(all(feature = "package-verification", any(target_os = "scriptos", test)))]
pub use service::{
    NamespaceResponsePage, NamespaceService, NamespaceServiceError, NamespaceServiceProgress,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_classify(path: &str, components: &[Segment]) -> Result<PathNode, ReadError> {
        let parts: Vec<&str> = components
            .iter()
            .map(|segment| component(path, *segment))
            .collect();
        let node = match parts.as_slice() {
            [] => PathNode::Directory,
            ["app" | "bin" | "data" | "deps" | "mnt" | "safe" | "tmp"] => PathNode::Directory,
            ["app", "dir"] | ["deps", "alias"] => PathNode::Directory,
            ["app", "file"] => PathNode::File {
                node: 0,
                object_index: 2,
            },
            ["deps", "alias", "file"] => PathNode::File {
                node: 7,
                object_index: 3,
            },
            ["deps", alias] if alias.len() == 64 && alias.bytes().all(|b| b == b'a') => {
                PathNode::Directory
            }
            ["deps", alias, object]
                if alias.len() == 64
                    && alias.bytes().all(|b| b == b'a')
                    && object.len() == 256
                    && object.bytes().all(|b| b == b'x') =>
            {
                PathNode::File {
                    node: 9,
                    object_index: 5,
                }
            }
            _ => PathNode::Missing,
        };
        Ok(node)
    }

    fn walk_fake(path: &str) -> Result<PathNode, ReadError> {
        walk_path(path, |components| fake_classify(path, components))
    }

    #[test]
    fn rejects_dot_and_parent_after_a_regular_file() {
        assert_eq!(walk_fake("/app/file/."), Err(ReadError::NotVisible));
        assert_eq!(walk_fake("/app/file/.."), Err(ReadError::NotVisible));
        assert_eq!(walk_fake("/app/file/child"), Err(ReadError::NotVisible));
    }

    #[test]
    fn parent_stops_at_visible_mount_and_root() {
        assert_eq!(walk_fake("/deps/alias/.."), Ok(PathNode::Directory));
        assert_eq!(walk_fake("/../.."), Ok(PathNode::Directory));
        assert_eq!(walk_fake("/deps/other/file"), Err(ReadError::NotVisible));
    }

    #[test]
    fn selected_mount_returns_its_original_node_and_object_index() {
        // The selected view's index list comes from node 7. An identical path in an unselected
        // node is absent from this iterator and cannot redirect the lookup.
        let path = "/deps/alias/lib/answer.so";
        let relative = [Segment { start: 12, len: 3 }, Segment { start: 16, len: 9 }];
        let selected = [(3, "lib/answer.so"), (5, "other/file")];
        assert_eq!(
            classify_object_entries(7, path, &relative, selected.into_iter().map(Ok),),
            Ok(PathNode::File {
                node: 7,
                object_index: 3,
            })
        );
    }

    #[test]
    fn accepts_the_frozen_327_byte_dependency_path_shape() {
        let alias = "a".repeat(64);
        let object = "x".repeat(256);
        let path = alloc::format!("/deps/{alias}/{object}");
        assert_eq!(path.len(), 327);
        assert_eq!(validate_read_request(&path, 0, 64), Ok(()));
        assert_eq!(
            walk_fake(&path),
            Ok(PathNode::File {
                node: 9,
                object_index: 5,
            })
        );
    }

    #[test]
    fn read_request_checks_path_and_range_bounds_before_resolution() {
        assert_eq!(
            validate_read_request("relative/file", 0, 1),
            Err(ReadError::InvalidRequest)
        );
        assert_eq!(
            validate_read_request("/app/a\0b", 0, 1),
            Err(ReadError::InvalidRequest)
        );
        assert_eq!(
            validate_read_request("/app/file", 0, 0),
            Err(ReadError::InvalidRequest)
        );
        assert_eq!(
            validate_read_request("/app/file", 0, 481),
            Err(ReadError::InvalidRequest)
        );
        assert_eq!(
            validate_read_request("/app/file", u64::MAX, 1),
            Err(ReadError::InvalidRequest)
        );
        assert_eq!(validate_read_request("/app/é", 0, 1), Ok(()));
    }

    #[test]
    fn checked_view_rejects_symlinks_and_unmodeled_mount_paths() {
        let link = shared::package_manifest::Object {
            path: "link",
            kind: ObjectKind::Symlink,
            byte_length: 0,
            hash: [0; 32],
        };
        let symlink_mounts = [ContentMount {
            path: String::from("/app"),
            node: 0,
            package_revision: [0; 32],
            objects: alloc::vec![(0, link)],
        }];
        assert_eq!(
            NamespaceContentView::from_checked(&symlink_mounts, &[0]).err(),
            Some(ReadError::Input)
        );

        let invalid_mounts = [ContentMount {
            path: String::from("/deps/alias/hidden"),
            node: 1,
            package_revision: [0; 32],
            objects: Vec::new(),
        }];
        assert_eq!(
            NamespaceContentView::from_checked(&invalid_mounts, &[0, 1]).err(),
            Some(ReadError::Input)
        );

        let invalid_alias = [ContentMount {
            path: String::from("/deps/unsafe\\alias"),
            node: 1,
            package_revision: [0; 32],
            objects: Vec::new(),
        }];
        assert_eq!(
            NamespaceContentView::from_checked(&invalid_alias, &[0, 1]).err(),
            Some(ReadError::Input)
        );
    }
}
