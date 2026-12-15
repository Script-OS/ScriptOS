//! Lore volume & workspace control-plane handlers (`lorectl`).
//!
//! Cleanly decoupled from VFS file/inode routing:
//! handles snapshots, rollbacks, `WorkspaceOverlay` commit/discard/merge/status, branch fork &
//! zero-copy CAS file handoff, `/trash` & `/shadow` lifecycle, `.sosa` archive / `.delta` sync
//! import/export (streaming via `MountNamespace` up to `VFS_LORE_FILE_MAX`), mark-and-sweep GC,
//! and `/pkg/@env` CAS atomic environment commits.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::Cell;

use fs::vfs::{validate_abs_path, MountNamespace, VFS_PATH_MAX};
use lore_store::fs::EntryKind;
use lore_store::{
    is_valid_branch_name, is_valid_import_branch, FsError, FsStore, WorkspaceOverlay,
    SHADOW_PREFIX, TRASH_PREFIX,
};
use shared::{Error, Message};
use oci_erofs::{
    ErofsFileType, ErofsReader, FallbackItem, OciErofsManifest, OciError, OciIngestOptions,
    OciStitcher, MANIFEST_FLAG_FALLBACK, MANIFEST_FLAG_LZ4,
};
use sos_services::cap_protocol::{CAP_FS_READ, CAP_SAFE_ACCESS};
use sos_services::grant::QueryScope;
use sos_services::pm_protocol::PM_PID;
use sos_services::store_protocol::{
    CMD_DELETE_BRANCH as STORE_CMD_DELETE_BRANCH, CMD_EXPORT_ARCHIVE as STORE_CMD_EXPORT_ARCHIVE,
    CMD_GC_COMPACT as STORE_CMD_GC_COMPACT, CMD_GET_SYNC_CLASS as STORE_CMD_GET_SYNC_CLASS,
    CMD_IMPORT_ARCHIVE as STORE_CMD_IMPORT_ARCHIVE, CMD_PURGE_TRASH as STORE_CMD_PURGE_TRASH,
    CMD_SET_SYNC_CLASS as STORE_CMD_SET_SYNC_CLASS,
    CMD_SYNC_ADV_BUILD as STORE_CMD_SYNC_ADV_BUILD,
    CMD_SYNC_APPLY_DELTA as STORE_CMD_SYNC_APPLY_DELTA,
    CMD_SYNC_EXPORT_DELTA as STORE_CMD_SYNC_EXPORT_DELTA,
    CMD_TRASH_BRANCH as STORE_CMD_TRASH_BRANCH, CMD_VOLUME_USAGE as STORE_CMD_VOLUME_USAGE,
    ERR_SUCCESS as STORE_ERR_SUCCESS, ST_PID,
};
use sos_services::syscall;
use sos_services::vfs_protocol::{
    CMD_ARCHIVE_EXPORT, CMD_ARCHIVE_IMPORT, CMD_COMMIT_OVERLAY, CMD_DISCARD_OVERLAY,
    CMD_DROP_SHADOW, CMD_FORK_CHILD, CMD_GC_COMPACT, CMD_GET_SYNC_CLASS, CMD_HANDOFF_FILE,
    CMD_INIT_TEMPLATE, CMD_LIST_BRANCHES, CMD_LIST_SYNC_MARKERS, CMD_MERGE_BRANCH,
    CMD_OCI_CAT, CMD_OCI_INGEST, CMD_OCI_INSPECT, CMD_OVERLAY_STATUS, CMD_PURGE_TRASH,
    CMD_RESTORE_TRASH, CMD_ROLLBACK, CMD_SET_SYNC_CLASS, CMD_SNAPSHOT, CMD_SYNC_ADV_BUILD,
    CMD_SYNC_APPLY_RAW_DELTA, CMD_SYNC_DELTA_FROM_WANT, CMD_SYNC_EXPORT_DELTA,
    CMD_SYNC_IMPORT_DELTA, CMD_SYNC_WANT_BUILD, CMD_TRASH_BRANCH, CMD_VOLUME_USAGE,
    CMD_WS_ENV_COMMIT, CMD_WS_ENV_LOAD, ERR_BADPATH, ERR_CAP_DENIED, ERR_ENV_CONFLICT,
    ERR_EXISTS, ERR_INVALID_ARG, ERR_ISDIR, ERR_NAMETOOLONG, ERR_NOENT, ERR_NOSPC, ERR_NOTDIR,
    ERR_ROFS, ERR_STORE, ERR_SUCCESS, FS_CONTENT_MAX, OCI_INGEST_INJECT_ETC, OCI_INGEST_LZ4,
    OCI_INGEST_SKIP_EXISTING, PATH2_OFF, VFS_LORE_FILE_MAX, VFS_LORE_TREE_MAX,
};

use super::ipc::{
    block_read, block_write, fs_err_code, payload_u32, payload_u64, pm_cap_query, reply,
    reply_mtime, send_msg_mut, store_code_to_vfs, vfs_err_code, wait_service_reply,
};
use super::lore_fs::{ensure_overlay, try_overlay_state};
use super::spaces::safe_lease_scope;
use super::store_ipc::{
    branch_tip_seq, store_export_bytes, store_import_bytes, store_init_template,
    store_inline_branch_cmd, store_list_branches, store_list_sync_markers, store_restore_trash,
    store_sync_delta_from_want, store_sync_path_cmd, store_sync_want_build, ChildBranchStore,
    StoreIpc,
};

const WS_ENV_BACKING_PATH: &str = "/pkg/@env";

#[inline]
pub fn is_lorectl_cmd(cmd: u8) -> bool {
    matches!(
        cmd,
        CMD_SNAPSHOT
            | CMD_ROLLBACK
            | CMD_COMMIT_OVERLAY
            | CMD_DISCARD_OVERLAY
            | CMD_MERGE_BRANCH
            | CMD_OVERLAY_STATUS
            | CMD_LIST_BRANCHES
            | CMD_INIT_TEMPLATE
            | CMD_FORK_CHILD
            | CMD_HANDOFF_FILE
            | CMD_TRASH_BRANCH
            | CMD_RESTORE_TRASH
            | CMD_PURGE_TRASH
            | CMD_SET_SYNC_CLASS
            | CMD_GET_SYNC_CLASS
            | CMD_LIST_SYNC_MARKERS
            | CMD_ARCHIVE_EXPORT
            | CMD_ARCHIVE_IMPORT
            | CMD_SYNC_EXPORT_DELTA
            | CMD_SYNC_IMPORT_DELTA
            | CMD_DROP_SHADOW
            | CMD_SYNC_ADV_BUILD
            | CMD_SYNC_WANT_BUILD
            | CMD_SYNC_DELTA_FROM_WANT
            | CMD_SYNC_APPLY_RAW_DELTA
            | CMD_GC_COMPACT
            | CMD_VOLUME_USAGE
            | CMD_WS_ENV_LOAD
            | CMD_WS_ENV_COMMIT
            | CMD_OCI_INGEST
            | CMD_OCI_INSPECT
            | CMD_OCI_CAT
    )
}

#[allow(clippy::too_many_arguments)]
pub fn dispatch_lorectl(
    requester: usize,
    is_confined_pkg: bool,
    cmd: u8,
    path: &str,
    aux_len: usize,
    data_off: usize,
    data_len: usize,
    io_off: u32,
    ns: &MountNamespace,
) {
    if is_confined_pkg && !matches!(cmd, CMD_SET_SYNC_CLASS | CMD_GET_SYNC_CLASS) {
        reply(cmd, ERR_CAP_DENIED, 0, 0);
        return;
    }
    match cmd {
        CMD_SNAPSHOT => fs_snapshot(path),
        CMD_ROLLBACK => fs_rollback(path),
        CMD_COMMIT_OVERLAY => fs_commit_overlay(),
        CMD_DISCARD_OVERLAY => fs_discard_overlay(),
        CMD_MERGE_BRANCH => fs_merge_branch(path),
        CMD_OVERLAY_STATUS => fs_overlay_status(data_off),
        CMD_LIST_BRANCHES => fs_list_branches(io_off, data_off),
        CMD_INIT_TEMPLATE => fs_init_template(io_off, data_off, data_len),
        CMD_FORK_CHILD => fs_fork_child(path),
        CMD_HANDOFF_FILE => fs_handoff_file(requester, data_off, data_len),
        CMD_TRASH_BRANCH => fs_trash_branch(path),
        CMD_RESTORE_TRASH => fs_restore_trash(data_off, data_len),
        CMD_PURGE_TRASH => fs_purge_trash(path),
        CMD_SET_SYNC_CLASS | CMD_GET_SYNC_CLASS => {
            fs_sync_class_cmd(requester, is_confined_pkg, cmd, path, io_off, ns)
        }
        CMD_LIST_SYNC_MARKERS => fs_list_sync_markers(data_off),
        CMD_ARCHIVE_EXPORT => fs_archive_export(requester, data_off, data_len, ns),
        CMD_ARCHIVE_IMPORT => fs_import_cmd(
            requester,
            CMD_ARCHIVE_EXPORT_OR_IMPORT_KIND_ARC,
            data_off,
            data_len,
            ns,
        ),
        CMD_SYNC_EXPORT_DELTA => fs_sync_export_delta(requester, data_off, data_len, ns),
        CMD_SYNC_IMPORT_DELTA => fs_import_cmd(
            requester,
            CMD_ARCHIVE_EXPORT_OR_IMPORT_KIND_DELTA,
            data_off,
            data_len,
            ns,
        ),
        CMD_DROP_SHADOW => fs_drop_shadow(path),
        CMD_SYNC_ADV_BUILD => fs_sync_adv_build(path, data_off),
        CMD_SYNC_WANT_BUILD => fs_sync_want_build(data_off, data_len),
        CMD_SYNC_DELTA_FROM_WANT => fs_sync_delta_from_want(path, data_off, data_len),
        CMD_SYNC_APPLY_RAW_DELTA => fs_sync_apply_raw_delta(path, data_off, data_len),
        CMD_GC_COMPACT => fs_store_passthrough(CMD_GC_COMPACT, STORE_CMD_GC_COMPACT),
        CMD_VOLUME_USAGE => fs_store_passthrough(CMD_VOLUME_USAGE, STORE_CMD_VOLUME_USAGE),
        CMD_WS_ENV_LOAD => fs_ws_env_load(data_off),
        CMD_WS_ENV_COMMIT => fs_ws_env_commit(io_off, data_off, data_len),
        CMD_OCI_INGEST => fs_oci_ingest(requester, path, data_off, data_len, io_off, ns),
        CMD_OCI_INSPECT => fs_oci_inspect(requester, path, data_off, data_len, io_off, ns),
        CMD_OCI_CAT => fs_oci_cat(requester, path, aux_len, data_off, data_len, io_off, ns),
        _ => reply(cmd, ERR_INVALID_ARG, 0, 0),
    }
}

const CMD_ARCHIVE_EXPORT_OR_IMPORT_KIND_ARC: u8 = 0;
const CMD_ARCHIVE_EXPORT_OR_IMPORT_KIND_DELTA: u8 = 1;

fn fs_sync_class_cmd(
    requester: usize,
    is_confined_pkg: bool,
    cmd: u8,
    path: &str,
    io_off: u32,
    ns: &MountNamespace,
) {
    if let Err(e) = validate_abs_path(path, VFS_PATH_MAX) {
        reply(cmd, vfs_err_code(&e), 0, 0);
        return;
    }
    if let Some(scope) = safe_lease_scope(path) {
        if requester != PM_PID
            && pm_cap_query(
                requester,
                CAP_SAFE_ACCESS,
                QueryScope::path_from_raw(scope.as_bytes()),
            )
            .0 != Error::Success as u32
        {
            reply(cmd, ERR_CAP_DENIED, 0, 0);
            return;
        }
    }
    let resolved = match ns.resolve_mount(path) {
        Ok(r) => r,
        Err(e) => {
            reply(cmd, vfs_err_code(&e), 0, 0);
            return;
        }
    };
    // Package-private `/safe/<pkg>` is always local-only and read-only for sync class changes.
    if is_confined_pkg && path.starts_with("/safe/") {
        if cmd == CMD_SET_SYNC_CLASS {
            reply(cmd, ERR_ROFS, 0, 0);
        } else {
            reply(cmd, ERR_SUCCESS, shared::app_fs::SYNC_CLASS_LOCAL_ONLY as u64, 0);
        }
        return;
    }
    let fs_type = resolved.mount.fs.fs_type();
    let is_ro = resolved.mount.is_readonly();
    // For confined packages `/data/...` is a bind-mount (`SubtreeFs`) over `LoreFs:/data/...`,
    // so the store-relative Lore path is `path` itself (`"/data/..."`).
    let lore_path = if is_confined_pkg { path } else { resolved.rel };
    if cmd == CMD_SET_SYNC_CLASS {
        if is_ro {
            reply(cmd, ERR_ROFS, 0, 0);
            return;
        }
        if fs_type != "lorefs" {
            reply(cmd, ERR_INVALID_ARG, 0, 0);
            return;
        }
        if io_off > shared::app_fs::SYNC_CLASS_LOCAL_ONLY {
            reply(cmd, ERR_INVALID_ARG, 0, 0);
            return;
        }
        match store_sync_path_cmd(STORE_CMD_SET_SYNC_CLASS, io_off as u8, lore_path) {
            Ok(_) => reply(cmd, ERR_SUCCESS, 0, 0),
            Err(code) => reply(cmd, code, 0, 0),
        }
    } else if is_ro || fs_type != "lorefs" {
        reply(cmd, ERR_SUCCESS, shared::app_fs::SYNC_CLASS_LOCAL_ONLY as u64, 0);
    } else {
        match store_sync_path_cmd(STORE_CMD_GET_SYNC_CLASS, 0, lore_path) {
            Ok(class) => reply(cmd, ERR_SUCCESS, class, 0),
            Err(code) => reply(cmd, code, 0, 0),
        }
    }
}

fn fs_snapshot(name: &str) {
    if !is_valid_branch_name(name) {
        reply(CMD_SNAPSHOT, ERR_BADPATH, 0, 0);
        return;
    }
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_SNAPSHOT, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let mut store = StoreIpc::new();
    let res = (|| -> Result<(), FsError> {
        let _ = st.overlay.commit(&mut store)?;
        store.branch_create(name)?;
        store.branch_switch(name)?;
        st.branch = String::from(name);
        Ok(())
    })();
    match res {
        Ok(()) => {
            let seq = branch_tip_seq(name).unwrap_or(0);
            reply(CMD_SNAPSHOT, ERR_SUCCESS, seq, 0);
        }
        Err(e) => reply(CMD_SNAPSHOT, fs_err_code(&e), 0, 0),
    }
}

fn fs_rollback(name: &str) {
    if !is_valid_branch_name(name) {
        reply(CMD_ROLLBACK, ERR_BADPATH, 0, 0);
        return;
    }
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_ROLLBACK, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let mut store = StoreIpc::new();
    let res = (|| -> Result<(), FsError> {
        let target_root = store.branch_root(name)?;
        let next_ov = WorkspaceOverlay::mount(st.ws_id, &store, target_root)?
            .with_tree_cap(VFS_LORE_TREE_MAX)
            .with_file_cap(VFS_LORE_FILE_MAX);
        store.branch_switch(name)?;
        st.overlay = next_ov;
        st.branch = String::from(name);
        Ok(())
    })();
    match res {
        Ok(()) => reply(CMD_ROLLBACK, ERR_SUCCESS, 0, 0),
        Err(e) => reply(CMD_ROLLBACK, fs_err_code(&e), 0, 0),
    }
}

fn fs_commit_overlay() {
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_COMMIT_OVERLAY, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let dirty_before = st.overlay.dirty_count() as u64;
    let mut store = StoreIpc::new();
    match st.overlay.commit(&mut store) {
        Ok(_) => {
            let seq = branch_tip_seq(&st.branch).unwrap_or(0);
            reply(CMD_COMMIT_OVERLAY, ERR_SUCCESS, dirty_before, seq);
        }
        Err(e) => reply(CMD_COMMIT_OVERLAY, fs_err_code(&e), 0, 0),
    }
}

fn fs_discard_overlay() {
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_DISCARD_OVERLAY, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let dropped = st.overlay.dirty_count() as u64;
    st.overlay.discard();
    reply(CMD_DISCARD_OVERLAY, ERR_SUCCESS, dropped, 0);
}

fn fs_merge_branch(name: &str) {
    if !is_valid_import_branch(name) {
        reply(CMD_MERGE_BRANCH, ERR_BADPATH, 0, 0);
        return;
    }
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_MERGE_BRANCH, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let store = StoreIpc::new();
    let res = (|| -> Result<(u64, u64), FsError> {
        let other_root = store.branch_root(name)?;
        let conflicts =
            st.overlay
                .merge_snapshot(&store, st.ws_id.wrapping_add(100), other_root)?;
        Ok((conflicts.len() as u64, st.overlay.dirty_count() as u64))
    })();
    match res {
        Ok((conflicts, dirty)) => reply(CMD_MERGE_BRANCH, ERR_SUCCESS, conflicts, dirty),
        Err(e) => reply(CMD_MERGE_BRANCH, fs_err_code(&e), 0, 0),
    }
}

fn fs_list_branches(mode: u32, data_off: usize) {
    let branches = match store_list_branches() {
        Ok(list) => list,
        Err(code) => {
            reply(CMD_LIST_BRANCHES, code, 0, 0);
            return;
        }
    };
    let mut out = String::new();
    let mut count = 0u64;
    for b in &branches {
        let item = match mode {
            1 => b.strip_prefix(TRASH_PREFIX),
            2 => b.strip_prefix(SHADOW_PREFIX),
            _ => (!b.starts_with(TRASH_PREFIX) && !b.starts_with(SHADOW_PREFIX))
                .then_some(b.as_str()),
        };
        if let Some(name) = item {
            out.push_str(name);
            out.push('\n');
            count += 1;
        }
    }
    let bytes = out.as_bytes();
    if bytes.len() > sos_services::store_protocol::MEGAPAGE - data_off {
        reply(CMD_LIST_BRANCHES, ERR_NOSPC, 0, 0);
        return;
    }
    block_write(data_off, bytes);
    reply(CMD_LIST_BRANCHES, ERR_SUCCESS, bytes.len() as u64, count);
}

fn fs_init_template(mode: u32, data_off: usize, data_len: usize) {
    if mode > 2 || data_len == 0 || data_len > 256 {
        reply(CMD_INIT_TEMPLATE, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut buf = [0u8; 256];
    block_read(data_off, &mut buf[..data_len]);
    let mut parts = buf[..data_len].splitn(3, |&b| b == 0);
    let (Some(tpl_b), Some(dst_b), _) = (parts.next(), parts.next(), parts.next()) else {
        reply(CMD_INIT_TEMPLATE, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let (Ok(tpl), Ok(dst)) = (core::str::from_utf8(tpl_b), core::str::from_utf8(dst_b)) else {
        reply(CMD_INIT_TEMPLATE, ERR_BADPATH, 0, 0);
        return;
    };
    if !is_valid_branch_name(tpl) || !is_valid_branch_name(dst) {
        reply(CMD_INIT_TEMPLATE, ERR_BADPATH, 0, 0);
        return;
    }
    match store_init_template(mode, &buf[..data_len]) {
        Ok((files, new_blobs)) => reply(CMD_INIT_TEMPLATE, ERR_SUCCESS, files, new_blobs),
        Err(code) => reply(CMD_INIT_TEMPLATE, code, 0, 0),
    }
}

fn fs_fork_child(child_name: &str) {
    if !is_valid_branch_name(child_name) {
        reply(CMD_FORK_CHILD, ERR_BADPATH, 0, 0);
        return;
    }
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_FORK_CHILD, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let dirty_captured = st.overlay.dirty_count() as u64;
    let mut child_ov = st.overlay.fork(st.ws_id.wrapping_add(1000));
    let mut store = StoreIpc::new();
    if dirty_captured == 0 {
        match store.branch_create(child_name) {
            Ok(()) => {
                let seq = branch_tip_seq(child_name).unwrap_or(0);
                reply(CMD_FORK_CHILD, ERR_SUCCESS, 0, seq);
            }
            Err(e) => reply(CMD_FORK_CHILD, fs_err_code(&FsError::Store(e)), 0, 0),
        }
        return;
    }
    if store.branch_root(child_name).is_ok() {
        reply(CMD_FORK_CHILD, ERR_EXISTS, 0, 0);
        return;
    }
    let mut child_store = ChildBranchStore {
        target: child_name,
        seq: Cell::new(0),
    };
    match child_ov.commit(&mut child_store) {
        Ok(_) => reply(CMD_FORK_CHILD, ERR_SUCCESS, dirty_captured, child_store.seq.get()),
        Err(e) => reply(CMD_FORK_CHILD, fs_err_code(&e), 0, 0),
    }
}

fn is_path_under(path: &str, prefix: &str) -> bool {
    path == prefix
        || (path.len() > prefix.len()
            && path.starts_with(prefix)
            && path.as_bytes()[prefix.len()] == b'/')
}

fn fs_handoff_file(requester: usize, data_off: usize, data_len: usize) {
    if data_len == 0 || data_len > 384 {
        reply(CMD_HANDOFF_FILE, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut buf = [0u8; 384];
    block_read(data_off, &mut buf[..data_len]);
    let mut parts = buf[..data_len].splitn(3, |&b| b == 0);
    let (Some(src_b), Some(sp_b), Some(dp_b)) = (parts.next(), parts.next(), parts.next()) else {
        reply(CMD_HANDOFF_FILE, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let (Ok(src_branch), Ok(src_path), Ok(dst_path)) = (
        core::str::from_utf8(src_b),
        core::str::from_utf8(sp_b),
        core::str::from_utf8(dp_b),
    ) else {
        reply(CMD_HANDOFF_FILE, ERR_BADPATH, 0, 0);
        return;
    };
    let valid_src_branch = is_valid_import_branch(src_branch)
        || src_branch
            .strip_prefix(TRASH_PREFIX)
            .is_some_and(is_valid_branch_name);
    if !valid_src_branch
        || validate_abs_path(src_path, VFS_PATH_MAX).is_err()
        || validate_abs_path(dst_path, VFS_PATH_MAX).is_err()
    {
        reply(CMD_HANDOFF_FILE, ERR_BADPATH, 0, 0);
        return;
    }
    if is_path_under(dst_path, "/bin")
        || is_path_under(dst_path, "/pkg")
        || is_path_under(dst_path, "/app")
        || is_path_under(dst_path, "/deps")
        || (is_path_under(dst_path, "/mnt") && !is_path_under(dst_path, "/mnt/disk"))
        || is_path_under(dst_path, "/trash")
        || is_path_under(dst_path, "/shadow")
    {
        reply(CMD_HANDOFF_FILE, ERR_ROFS, 0, 0);
        return;
    }
    if is_path_under(dst_path, "/tmp") || is_path_under(dst_path, "/mnt/disk") {
        reply(CMD_HANDOFF_FILE, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if is_path_under(src_path, "/pkg")
        || is_path_under(src_path, "/app")
        || is_path_under(src_path, "/deps")
    {
        reply(CMD_HANDOFF_FILE, ERR_CAP_DENIED, 0, 0);
        return;
    }
    if requester != PM_PID {
        for p in [src_path, dst_path] {
            if is_path_under(p, "/safe")
                && pm_cap_query(
                    requester,
                    CAP_SAFE_ACCESS,
                    QueryScope::path_from_raw(p.as_bytes()),
                )
                .0 != Error::Success as u32
            {
                reply(CMD_HANDOFF_FILE, ERR_CAP_DENIED, 0, 0);
                return;
            }
        }
    }
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_HANDOFF_FILE, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let store = StoreIpc::new();
    let res = (|| -> Result<(usize, bool), FsError> {
        let src_root = store.branch_root(src_branch)?;
        WorkspaceOverlay::handoff_file(
            &store,
            src_root,
            src_path,
            &mut st.overlay,
            dst_path,
            syscall::time(),
        )
    })();
    match res {
        Ok((size, reused)) => {
            reply(CMD_HANDOFF_FILE, ERR_SUCCESS, size as u64, u64::from(reused))
        }
        Err(e) => reply(CMD_HANDOFF_FILE, fs_err_code(&e), 0, 0),
    }
}

fn fs_trash_branch(name: &str) {
    if !is_valid_branch_name(name) {
        reply(CMD_TRASH_BRANCH, ERR_BADPATH, 0, 0);
        return;
    }
    match store_inline_branch_cmd(STORE_CMD_TRASH_BRANCH, name) {
        Ok(()) => reply(CMD_TRASH_BRANCH, ERR_SUCCESS, 0, 0),
        Err(code) => reply(CMD_TRASH_BRANCH, code, 0, 0),
    }
}

fn fs_restore_trash(data_off: usize, data_len: usize) {
    if data_len == 0 || data_len > 128 {
        reply(CMD_RESTORE_TRASH, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut buf = [0u8; 128];
    block_read(data_off, &mut buf[..data_len]);
    let Some(sep) = buf[..data_len].iter().position(|&b| b == 0) else {
        reply(CMD_RESTORE_TRASH, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let (Ok(name), Ok(dst)) = (
        core::str::from_utf8(&buf[..sep]),
        core::str::from_utf8(&buf[sep + 1..data_len]),
    ) else {
        reply(CMD_RESTORE_TRASH, ERR_BADPATH, 0, 0);
        return;
    };
    if !is_valid_branch_name(name) || !is_valid_branch_name(dst) {
        reply(CMD_RESTORE_TRASH, ERR_BADPATH, 0, 0);
        return;
    }
    match store_restore_trash(name, dst) {
        Ok(()) => reply(CMD_RESTORE_TRASH, ERR_SUCCESS, 0, 0),
        Err(code) => reply(CMD_RESTORE_TRASH, code, 0, 0),
    }
}

fn fs_purge_trash(name: &str) {
    if !is_valid_branch_name(name) {
        reply(CMD_PURGE_TRASH, ERR_BADPATH, 0, 0);
        return;
    }
    match store_inline_branch_cmd(STORE_CMD_PURGE_TRASH, name) {
        Ok(()) => reply(CMD_PURGE_TRASH, ERR_SUCCESS, 0, 0),
        Err(code) => reply(CMD_PURGE_TRASH, code, 0, 0),
    }
}

fn fs_list_sync_markers(data_off: usize) {
    match store_list_sync_markers() {
        Ok((raw, count)) => {
            if raw.len() > sos_services::store_protocol::MEGAPAGE - data_off {
                reply(CMD_LIST_SYNC_MARKERS, ERR_NOSPC, 0, 0);
                return;
            }
            block_write(data_off, &raw);
            reply(CMD_LIST_SYNC_MARKERS, ERR_SUCCESS, raw.len() as u64, count);
        }
        Err(code) => reply(CMD_LIST_SYNC_MARKERS, code, 0, 0),
    }
}

fn fs_drop_shadow(short_name: &str) {
    if !is_valid_branch_name(short_name) {
        reply(CMD_DROP_SHADOW, ERR_BADPATH, 0, 0);
        return;
    }
    let full = alloc::format!("{SHADOW_PREFIX}{short_name}");
    match store_inline_branch_cmd(STORE_CMD_DELETE_BRANCH, &full) {
        Ok(()) => reply(CMD_DROP_SHADOW, ERR_SUCCESS, 0, 0),
        Err(code) => reply(CMD_DROP_SHADOW, code, 0, 0),
    }
}

fn fs_sync_adv_build(branch: &str, data_off: usize) {
    if !branch.is_empty() && !is_valid_import_branch(branch) {
        reply(CMD_SYNC_ADV_BUILD, ERR_BADPATH, 0, 0);
        return;
    }
    match store_export_bytes(STORE_CMD_SYNC_ADV_BUILD, branch.as_bytes()) {
        Ok((bytes, excluded)) => {
            if bytes.len() > FS_CONTENT_MAX
                || data_off > sos_services::store_protocol::MEGAPAGE - bytes.len()
            {
                reply(CMD_SYNC_ADV_BUILD, ERR_NOSPC, 0, 0);
                return;
            }
            block_write(data_off, &bytes);
            reply(CMD_SYNC_ADV_BUILD, ERR_SUCCESS, bytes.len() as u64, excluded);
        }
        Err(code) => reply(CMD_SYNC_ADV_BUILD, code, 0, 0),
    }
}

fn fs_sync_want_build(data_off: usize, data_len: usize) {
    if data_len == 0
        || data_len > FS_CONTENT_MAX
        || data_off > sos_services::store_protocol::MEGAPAGE - data_len
    {
        reply(CMD_SYNC_WANT_BUILD, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut adv_bytes = vec![0u8; data_len];
    block_read(data_off, &mut adv_bytes);
    match store_sync_want_build(&adv_bytes) {
        Ok((want_bytes, missing)) => {
            if want_bytes.len() > FS_CONTENT_MAX
                || data_off > sos_services::store_protocol::MEGAPAGE - want_bytes.len()
            {
                reply(CMD_SYNC_WANT_BUILD, ERR_NOSPC, 0, 0);
                return;
            }
            block_write(data_off, &want_bytes);
            reply(
                CMD_SYNC_WANT_BUILD,
                ERR_SUCCESS,
                want_bytes.len() as u64,
                missing,
            );
        }
        Err(code) => reply(CMD_SYNC_WANT_BUILD, code, 0, 0),
    }
}

fn fs_sync_delta_from_want(branch: &str, data_off: usize, data_len: usize) {
    if !branch.is_empty() && !is_valid_import_branch(branch) {
        reply(CMD_SYNC_DELTA_FROM_WANT, ERR_BADPATH, 0, 0);
        return;
    }
    if data_len == 0
        || data_len > FS_CONTENT_MAX
        || data_off > sos_services::store_protocol::MEGAPAGE - data_len
    {
        reply(CMD_SYNC_DELTA_FROM_WANT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut want_bytes = vec![0u8; data_len];
    block_read(data_off, &mut want_bytes);
    match store_sync_delta_from_want(branch, &want_bytes) {
        Ok((delta_bytes, wanted)) => {
            if delta_bytes.len() > FS_CONTENT_MAX
                || data_off > sos_services::store_protocol::MEGAPAGE - delta_bytes.len()
            {
                reply(CMD_SYNC_DELTA_FROM_WANT, ERR_NOSPC, 0, 0);
                return;
            }
            block_write(data_off, &delta_bytes);
            reply(
                CMD_SYNC_DELTA_FROM_WANT,
                ERR_SUCCESS,
                delta_bytes.len() as u64,
                wanted,
            );
        }
        Err(code) => reply(CMD_SYNC_DELTA_FROM_WANT, code, 0, 0),
    }
}

fn remount_if_current_branch(target_branch: &str) {
    if let Some(st) = try_overlay_state() {
        if st.branch == target_branch {
            let store = StoreIpc::new();
            if let Ok(root) = store.branch_root(target_branch) {
                if let Ok(next_ov) = WorkspaceOverlay::mount(st.ws_id, &store, root) {
                    st.overlay = next_ov
                        .with_tree_cap(VFS_LORE_TREE_MAX)
                        .with_file_cap(VFS_LORE_FILE_MAX);
                }
            }
        }
    }
}

fn fs_sync_apply_raw_delta(target_branch: &str, data_off: usize, data_len: usize) {
    if !is_valid_import_branch(target_branch) {
        reply(CMD_SYNC_APPLY_RAW_DELTA, ERR_BADPATH, 0, 0);
        return;
    }
    if data_len == 0
        || data_len > FS_CONTENT_MAX
        || data_off > sos_services::store_protocol::MEGAPAGE - data_len
    {
        reply(CMD_SYNC_APPLY_RAW_DELTA, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut delta_bytes = vec![0u8; data_len];
    block_read(data_off, &mut delta_bytes);
    match store_import_bytes(STORE_CMD_SYNC_APPLY_DELTA, target_branch, &delta_bytes) {
        Ok((new_objs, dedup_objs)) => {
            remount_if_current_branch(target_branch);
            reply(CMD_SYNC_APPLY_RAW_DELTA, ERR_SUCCESS, new_objs, dedup_objs);
        }
        Err(code) => reply(CMD_SYNC_APPLY_RAW_DELTA, code, 0, 0),
    }
}

fn vfs_read_file_internal(
    requester: usize,
    path: &str,
    ns: &MountNamespace,
) -> Result<Vec<u8>, u32> {
    validate_abs_path(path, VFS_PATH_MAX).map_err(|e| vfs_err_code(&e))?;
    if path.starts_with("/trash") || path.starts_with("/shadow") {
        let resolved = ns.resolve_mount(path).map_err(|e| vfs_err_code(&e))?;
        if resolved.mount.fs.fs_type() == "lore-ro" {
            return Err(ERR_INVALID_ARG);
        }
    }
    if let Some(scope) = safe_lease_scope(path) {
        if requester != PM_PID
            && pm_cap_query(
                requester,
                CAP_SAFE_ACCESS,
                QueryScope::path_from_raw(scope.as_bytes()),
            )
            .0 != Error::Success as u32
        {
            return Err(ERR_CAP_DENIED);
        }
    }
    let meta = ns.stat(path).map_err(|e| vfs_err_code(&e))?;
    if meta.kind == fs::vfs::NodeKind::Dir {
        return Err(ERR_ISDIR);
    }
    if meta.size > VFS_LORE_FILE_MAX as u64 {
        return Err(ERR_NAMETOOLONG);
    }
    let len = meta.size as usize;
    let mut out = vec![0u8; len];
    let mut got = 0usize;
    while got < len {
        let n = ns
            .read_at(path, got as u64, &mut out[got..])
            .map_err(|e| vfs_err_code(&e))?;
        if n == 0 {
            break;
        }
        got += n;
    }
    out.truncate(got);
    Ok(out)
}

fn vfs_write_file_internal(
    requester: usize,
    path: &str,
    data: &[u8],
    ns: &MountNamespace,
) -> Result<(), u32> {
    if data.len() > VFS_LORE_FILE_MAX {
        return Err(ERR_NOSPC);
    }
    validate_abs_path(path, VFS_PATH_MAX).map_err(|e| vfs_err_code(&e))?;
    if let Some(scope) = safe_lease_scope(path) {
        if requester != PM_PID
            && pm_cap_query(
                requester,
                CAP_SAFE_ACCESS,
                QueryScope::path_from_raw(scope.as_bytes()),
            )
            .0 != Error::Success as u32
        {
            return Err(ERR_CAP_DENIED);
        }
    }
    ns.write_path(path, 0, false, true, data, syscall::time())
        .map(|_| ())
        .map_err(|e| vfs_err_code(&e))
}

fn fs_export_to_file(
    requester: usize,
    vfs_cmd: u8,
    store_cmd: u8,
    store_arg: &[u8],
    dst_path: &str,
    ns: &MountNamespace,
) {
    let (bytes, meta) = match store_export_bytes(store_cmd, store_arg) {
        Ok(res) => res,
        Err(code) => {
            reply(vfs_cmd, code, 0, 0);
            return;
        }
    };
    match vfs_write_file_internal(requester, dst_path, &bytes, ns) {
        Ok(()) => reply(vfs_cmd, ERR_SUCCESS, bytes.len() as u64, meta),
        Err(code) => reply(vfs_cmd, code, 0, 0),
    }
}

fn fs_archive_export(requester: usize, data_off: usize, data_len: usize, ns: &MountNamespace) {
    if data_len == 0 || data_len > 256 {
        reply(CMD_ARCHIVE_EXPORT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut buf = [0u8; 256];
    block_read(data_off, &mut buf[..data_len]);
    let Some(sep) = buf[..data_len].iter().position(|&b| b == 0) else {
        reply(CMD_ARCHIVE_EXPORT, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let (Ok(branch), Ok(dst_path)) = (
        core::str::from_utf8(&buf[..sep]),
        core::str::from_utf8(&buf[sep + 1..data_len]),
    ) else {
        reply(CMD_ARCHIVE_EXPORT, ERR_BADPATH, 0, 0);
        return;
    };
    if !branch.is_empty() && !is_valid_import_branch(branch) {
        reply(CMD_ARCHIVE_EXPORT, ERR_BADPATH, 0, 0);
        return;
    }
    fs_export_to_file(
        requester,
        CMD_ARCHIVE_EXPORT,
        STORE_CMD_EXPORT_ARCHIVE,
        branch.as_bytes(),
        dst_path,
        ns,
    );
}

fn fs_sync_export_delta(requester: usize, data_off: usize, data_len: usize, ns: &MountNamespace) {
    if data_len == 0 || data_len > 256 {
        reply(CMD_SYNC_EXPORT_DELTA, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut buf = [0u8; 256];
    block_read(data_off, &mut buf[..data_len]);
    let mut parts = buf[..data_len].splitn(3, |&b| b == 0);
    let (Some(src_b), Some(base_b), Some(dst_b)) = (parts.next(), parts.next(), parts.next())
    else {
        reply(CMD_SYNC_EXPORT_DELTA, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let (Ok(src), Ok(base), Ok(dst_path)) = (
        core::str::from_utf8(src_b),
        core::str::from_utf8(base_b),
        core::str::from_utf8(dst_b),
    ) else {
        reply(CMD_SYNC_EXPORT_DELTA, ERR_BADPATH, 0, 0);
        return;
    };
    if !is_valid_import_branch(src) || (!base.is_empty() && !is_valid_import_branch(base)) {
        reply(CMD_SYNC_EXPORT_DELTA, ERR_BADPATH, 0, 0);
        return;
    }
    let store_arg_len = src_b.len() + 1 + base_b.len();
    fs_export_to_file(
        requester,
        CMD_SYNC_EXPORT_DELTA,
        STORE_CMD_SYNC_EXPORT_DELTA,
        &buf[..store_arg_len],
        dst_path,
        ns,
    );
}

fn fs_import_cmd(
    requester: usize,
    kind: u8,
    data_off: usize,
    data_len: usize,
    ns: &MountNamespace,
) {
    let (vfs_cmd, store_cmd) = if kind == CMD_ARCHIVE_EXPORT_OR_IMPORT_KIND_ARC {
        (CMD_ARCHIVE_IMPORT, STORE_CMD_IMPORT_ARCHIVE)
    } else {
        (CMD_SYNC_IMPORT_DELTA, STORE_CMD_SYNC_APPLY_DELTA)
    };
    if data_len == 0 || data_len > 256 {
        reply(vfs_cmd, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut buf = [0u8; 256];
    block_read(data_off, &mut buf[..data_len]);
    let Some(sep) = buf[..data_len].iter().position(|&b| b == 0) else {
        reply(vfs_cmd, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let (Ok(src_path), Ok(target_branch)) = (
        core::str::from_utf8(&buf[..sep]),
        core::str::from_utf8(&buf[sep + 1..data_len]),
    ) else {
        reply(vfs_cmd, ERR_BADPATH, 0, 0);
        return;
    };
    if !is_valid_import_branch(target_branch) {
        reply(vfs_cmd, ERR_BADPATH, 0, 0);
        return;
    }
    let bytes = match vfs_read_file_internal(requester, src_path, ns) {
        Ok(b) => b,
        Err(code) => {
            reply(vfs_cmd, code, 0, 0);
            return;
        }
    };
    match store_import_bytes(store_cmd, target_branch, &bytes) {
        Ok((new_objs, dedup_objs)) => {
            remount_if_current_branch(target_branch);
            reply(vfs_cmd, ERR_SUCCESS, new_objs, dedup_objs);
        }
        Err(code) => reply(vfs_cmd, code, 0, 0),
    }
}

fn fs_overlay_status(data_off: usize) {
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_OVERLAY_STATUS, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let b = st.branch.as_bytes();
    let blen = b.len().min(32);
    block_write(data_off, &b[..blen]);
    block_write(data_off + blen, &[0]);
    let base_root = st.overlay.base_root();
    let root_bytes = base_root.as_bytes();
    let prefix = u64::from_le_bytes([
        root_bytes[0],
        root_bytes[1],
        root_bytes[2],
        root_bytes[3],
        root_bytes[4],
        root_bytes[5],
        root_bytes[6],
        root_bytes[7],
    ]);
    let dirty = st.overlay.dirty_count() as u64;
    reply(CMD_OVERLAY_STATUS, ERR_SUCCESS, dirty, prefix);
}

fn fs_store_passthrough(vfs_cmd: u8, store_cmd: u8) {
    let req = send_msg_mut();
    *req = Message::new();
    req.payload[0] = store_cmd;
    if syscall::ipc_send(ST_PID, req) != Error::Success {
        reply(vfs_cmd, ERR_STORE, 0, 0);
        return;
    }
    let st_reply = wait_service_reply(ST_PID, store_cmd);
    let code = payload_u32(&st_reply, 4);
    if code != STORE_ERR_SUCCESS {
        reply(vfs_cmd, store_code_to_vfs(code), 0, 0);
        return;
    }
    if vfs_cmd == CMD_GC_COMPACT {
        super::store_ipc::mm_cache_drop_self();
    }
    reply_mtime(
        vfs_cmd,
        ERR_SUCCESS,
        payload_u64(&st_reply, 8),
        payload_u64(&st_reply, 16),
        payload_u64(&st_reply, 24),
    );
}

fn fs_ws_env_load(data_off: usize) {
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_WS_ENV_LOAD, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let store = StoreIpc::new();
    match st.overlay.read(&store, WS_ENV_BACKING_PATH) {
        Ok(raw) => match sos_services::ws_env::decode_senv(&raw) {
            Ok((rev, packed)) => {
                if data_off > sos_services::store_protocol::MEGAPAGE - packed.len() {
                    reply(CMD_WS_ENV_LOAD, ERR_INVALID_ARG, 0, 0);
                    return;
                }
                block_write(data_off, packed);
                reply(CMD_WS_ENV_LOAD, ERR_SUCCESS, packed.len() as u64, rev as u64);
            }
            Err(_) => reply(CMD_WS_ENV_LOAD, ERR_STORE, 0, 0),
        },
        Err(FsError::NotFound { .. }) => {
            let mut def = [0u8; 128];
            let n = sos_services::ws_env::default_base_packed(&mut def).unwrap_or(4);
            if data_off > sos_services::store_protocol::MEGAPAGE - n {
                reply(CMD_WS_ENV_LOAD, ERR_INVALID_ARG, 0, 0);
                return;
            }
            block_write(data_off, &def[..n]);
            reply(CMD_WS_ENV_LOAD, ERR_SUCCESS, n as u64, 0);
        }
        Err(e) => reply(CMD_WS_ENV_LOAD, fs_err_code(&e), 0, 0),
    }
}

fn fs_ws_env_commit(expected_rev: u32, data_off: usize, data_len: usize) {
    if !(4..=shared::startup::ENV_SIZE).contains(&data_len)
        || data_off > sos_services::store_protocol::MEGAPAGE - data_len
    {
        reply(CMD_WS_ENV_COMMIT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut packed = vec![0u8; data_len];
    block_read(data_off, &mut packed);
    let Ok(var_count) = sos_services::ws_env::validate_canonical(&packed) else {
        reply(CMD_WS_ENV_COMMIT, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_WS_ENV_COMMIT, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let mut store = StoreIpc::new();
    let current_rev = match st.overlay.read(&store, WS_ENV_BACKING_PATH) {
        Ok(raw) => match sos_services::ws_env::decode_senv(&raw) {
            Ok((rev, _)) => rev,
            Err(_) => {
                reply(CMD_WS_ENV_COMMIT, ERR_STORE, 0, 0);
                return;
            }
        },
        Err(FsError::NotFound { .. }) => 0,
        Err(e) => {
            reply(CMD_WS_ENV_COMMIT, fs_err_code(&e), 0, 0);
            return;
        }
    };
    if current_rev != expected_rev {
        reply(CMD_WS_ENV_COMMIT, ERR_ENV_CONFLICT, 0, current_rev as u64);
        return;
    }
    let Some(new_rev) = current_rev.checked_add(1) else {
        reply(CMD_WS_ENV_COMMIT, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let mut senv_buf = vec![0u8; sos_services::ws_env::SENV_HEADER_LEN + data_len];
    let Ok(senv_len) = sos_services::ws_env::encode_senv(new_rev, &packed, &mut senv_buf) else {
        reply(CMD_WS_ENV_COMMIT, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let now = syscall::time();
    let res = if st.overlay.dirty_count() == 0 {
        (|| -> Result<(), FsError> {
            match st.overlay.stat_meta("/pkg") {
                Ok((EntryKind::Dir, _, _)) => {}
                Err(FsError::NotFound { .. }) => st.overlay.mkdir("/pkg", now)?,
                Ok(_) => {
                    return Err(FsError::NotADirectory {
                        path: String::from("/pkg"),
                    })
                }
                Err(e) => return Err(e),
            }
            st.overlay
                .write(WS_ENV_BACKING_PATH, &senv_buf[..senv_len], now)?;
            let _ = st.overlay.commit(&mut store)?;
            Ok(())
        })()
    } else {
        (|| -> Result<(), FsError> {
            let mut base_ov =
                WorkspaceOverlay::mount(st.ws_id, &store, st.overlay.base_root())?
                    .with_tree_cap(VFS_LORE_TREE_MAX)
                    .with_file_cap(VFS_LORE_FILE_MAX);
            match base_ov.stat_meta("/pkg") {
                Ok((EntryKind::Dir, _, _)) => {}
                Err(FsError::NotFound { .. }) => base_ov.mkdir("/pkg", now)?,
                Ok(_) => {
                    return Err(FsError::NotADirectory {
                        path: String::from("/pkg"),
                    })
                }
                Err(e) => return Err(e),
            }
            base_ov.write(WS_ENV_BACKING_PATH, &senv_buf[..senv_len], now)?;
            let _ = base_ov.commit(&mut store)?;
            let _ = base_ov.merge_overlay(&st.overlay);
            st.overlay = base_ov;
            Ok(())
        })()
    };
    match res {
        Ok(()) => reply(CMD_WS_ENV_COMMIT, ERR_SUCCESS, new_rev as u64, var_count as u64),
        Err(e) => reply(CMD_WS_ENV_COMMIT, fs_err_code(&e), 0, 0),
    }
}

fn oci_err_to_vfs(e: OciError) -> u32 {
    match e {
        OciError::NotFound => ERR_NOENT,
        OciError::NotADirectory => ERR_NOTDIR,
        OciError::IsADirectory => ERR_ISDIR,
        OciError::UnsafePath | OciError::SymlinkLoop => ERR_BADPATH,
        OciError::QuotaExceeded(_) => ERR_NOSPC,
        OciError::CasBackend => ERR_STORE,
        OciError::MalformedTar | OciError::CorruptLz4 | OciError::CorruptManifest => {
            ERR_INVALID_ARG
        }
    }
}

fn fs_oci_ingest(
    requester: usize,
    dst_ocim_path: &str,
    data_off: usize,
    data_len: usize,
    flags: u32,
    ns: &MountNamespace,
) {
    if !(2..=1024).contains(&data_len)
        || data_off > sos_services::store_protocol::MEGAPAGE - data_len
    {
        reply(CMD_OCI_INGEST, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut raw = vec![0u8; data_len];
    block_read(data_off, &mut raw);
    let layer_count = raw[0] as usize;
    if !(1..=8).contains(&layer_count) {
        reply(CMD_OCI_INGEST, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut layer_paths: Vec<&str> = Vec::with_capacity(layer_count);
    for part in raw[1..].split(|&b| b == 0).filter(|s| !s.is_empty()) {
        let Ok(s) = core::str::from_utf8(part) else {
            reply(CMD_OCI_INGEST, ERR_BADPATH, 0, 0);
            return;
        };
        if validate_abs_path(s, VFS_PATH_MAX).is_err() {
            reply(CMD_OCI_INGEST, ERR_BADPATH, 0, 0);
            return;
        }
        layer_paths.push(s);
    }
    if layer_paths.len() != layer_count {
        reply(CMD_OCI_INGEST, ERR_INVALID_ARG, 0, 0);
        return;
    }

    let opts = OciIngestOptions {
        enable_lz4: (flags & OCI_INGEST_LZ4) != 0,
        ..OciIngestOptions::default()
    };
    let mut stitcher = OciStitcher::new(opts);
    let mut store = StoreIpc::new();

    for tar_path in &layer_paths {
        if requester != PM_PID
            && pm_cap_query(
                requester,
                CAP_FS_READ,
                QueryScope::path_from_raw(tar_path.as_bytes()),
            )
            .0 != Error::Success as u32
        {
            reply(CMD_OCI_INGEST, ERR_CAP_DENIED, 0, 0);
            return;
        }
        let tar_bytes = match vfs_read_file_internal(requester, tar_path, ns) {
            Ok(b) => b,
            Err(code) => {
                reply(CMD_OCI_INGEST, code, 0, 0);
                return;
            }
        };
        if let Err(e) = stitcher.ingest_tar_layer(&mut store, &tar_bytes) {
            reply(CMD_OCI_INGEST, oci_err_to_vfs(e), 0, 0);
            return;
        }
    }

    if (flags & OCI_INGEST_INJECT_ETC) != 0 {
        if let Err(e) = stitcher.inject_virtual_file(
            &mut store,
            "/etc/sos-oci-release",
            0o644,
            b"RUNTIME=ScriptOS-oci-erofs\nFORMAT=SOSOCIv1\n",
        ) {
            reply(CMD_OCI_INGEST, oci_err_to_vfs(e), 0, 0);
            return;
        }
        if let Err(e) = stitcher.inject_virtual_file(
            &mut store,
            "/sbin/sos-init",
            0o755,
            b"#!/bin/sh\nexec \"$@\"\n",
        ) {
            reply(CMD_OCI_INGEST, oci_err_to_vfs(e), 0, 0);
            return;
        }
    }

    if (flags & OCI_INGEST_SKIP_EXISTING) != 0 {
        let fallback_items = [
            FallbackItem::Dir {
                path: "usr/bin",
                mode: 0o755,
            },
            FallbackItem::File {
                path: "usr/bin/sos-busybox",
                mode: 0o755,
                data: b"SOS-DISTROLESS-FALLBACK-SH\n",
            },
            FallbackItem::Symlink {
                path: "usr/bin/sh",
                target: "sos-busybox",
            },
            FallbackItem::Symlink {
                path: "bin/sh",
                target: "/usr/bin/sos-busybox",
            },
        ];
        if let Err(e) = stitcher.ensure_distroless_fallback(&mut store, &fallback_items) {
            reply(CMD_OCI_INGEST, oci_err_to_vfs(e), 0, 0);
            return;
        }
    }

    let manifest = match stitcher.build_manifest() {
        Ok(m) => m,
        Err(e) => {
            reply(CMD_OCI_INGEST, oci_err_to_vfs(e), 0, 0);
            return;
        }
    };
    let wire = manifest.encode();
    if let Err(code) = vfs_write_file_internal(requester, dst_ocim_path, &wire, ns) {
        reply(CMD_OCI_INGEST, code, 0, 0);
        return;
    }
    let s = &manifest.summary;
    let val0 = u64::from(s.inode_count) | (u64::from(s.unique_clusters) << 32);
    let val1 = u64::from(s.dedup_clusters) | ((wire.len() as u64) << 32);
    reply_mtime(CMD_OCI_INGEST, ERR_SUCCESS, val0, val1, s.raw_data_bytes);
}

fn fs_oci_inspect(
    requester: usize,
    ocim_path: &str,
    data_off: usize,
    data_len: usize,
    mode: u32,
    ns: &MountNamespace,
) {
    if data_len > 255 || data_off > sos_services::store_protocol::MEGAPAGE - data_len {
        reply(CMD_OCI_INSPECT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut inner_buf = [0u8; 255];
    if data_len > 0 {
        block_read(data_off, &mut inner_buf[..data_len]);
    }
    let inner_path = if data_len == 0 {
        "/"
    } else {
        match core::str::from_utf8(&inner_buf[..data_len]) {
            Ok(s) if !s.is_empty() => s,
            Ok(_) => "/",
            Err(_) => {
                reply(CMD_OCI_INSPECT, ERR_BADPATH, 0, 0);
                return;
            }
        }
    };

    let raw = match vfs_read_file_internal(requester, ocim_path, ns) {
        Ok(b) => b,
        Err(code) => {
            reply(CMD_OCI_INSPECT, code, 0, 0);
            return;
        }
    };
    let manifest = match OciErofsManifest::decode(&raw) {
        Ok(m) => m,
        Err(e) => {
            reply(CMD_OCI_INSPECT, oci_err_to_vfs(e), 0, 0);
            return;
        }
    };
    let reader = match ErofsReader::new(&manifest) {
        Ok(r) => r,
        Err(e) => {
            reply(CMD_OCI_INSPECT, oci_err_to_vfs(e), 0, 0);
            return;
        }
    };

    let mut out = String::new();
    let s = &manifest.summary;
    if mode == 0 {
        let lz4 = if (s.flags & MANIFEST_FLAG_LZ4) != 0 {
            "on"
        } else {
            "off"
        };
        let fb = if (s.flags & MANIFEST_FLAG_FALLBACK) != 0 {
            "yes"
        } else {
            "no"
        };
        out.push_str(&alloc::format!(
            "format: SOSOCI/v1 (EROFS 0xe0f5e1e2, blksz=4096, lz4={lz4}, fallback={fb})\n"
        ));
        out.push_str(&alloc::format!(
            "inodes={} meta_blks={} vblks={} extents={}\n",
            s.inode_count, s.meta_blocks, s.virtual_blocks, s.extent_count
        ));
        out.push_str(&alloc::format!(
            "clusters: unique={} dedup={} raw={}B stored={}B\n",
            s.unique_clusters, s.dedup_clusters, s.raw_data_bytes, s.stored_data_bytes
        ));
    }
    let (_nid, ino) = match reader.lookup_path(inner_path) {
        Ok(r) => r,
        Err(e) => {
            reply(CMD_OCI_INSPECT, oci_err_to_vfs(e), 0, 0);
            return;
        }
    };
    match ino.file_type() {
        ErofsFileType::Directory => {
            let entries = match reader.read_dir(inner_path) {
                Ok(v) => v,
                Err(e) => {
                    reply(CMD_OCI_INSPECT, oci_err_to_vfs(e), 0, 0);
                    return;
                }
            };
            for (name, ft, child_nid) in entries {
                match ft {
                    ErofsFileType::Directory => {
                        out.push_str(&alloc::format!("d {name}/\n"));
                    }
                    ErofsFileType::Symlink => {
                        let target = reader
                            .read_symlink_target(child_nid)
                            .unwrap_or_else(|_| String::from("?"));
                        out.push_str(&alloc::format!("l {name} -> {target}\n"));
                    }
                    ErofsFileType::RegularFile => {
                        let sz = reader.read_inode(child_nid).map(|i| i.size).unwrap_or(0);
                        out.push_str(&alloc::format!("f {name} ({sz}B)\n"));
                    }
                    ErofsFileType::Unknown => {
                        out.push_str(&alloc::format!("? {name}\n"));
                    }
                }
            }
        }
        ErofsFileType::RegularFile => {
            out.push_str(&alloc::format!(
                "f {inner_path} ({}B, mode=0o{:o})\n",
                ino.size,
                ino.mode & 0o7777
            ));
        }
        ErofsFileType::Symlink | ErofsFileType::Unknown => {
            out.push_str(&alloc::format!("? {inner_path}\n"));
        }
    }
    let bytes = out.as_bytes();
    if bytes.len() > FS_CONTENT_MAX
        || data_off > sos_services::store_protocol::MEGAPAGE - bytes.len()
    {
        reply(CMD_OCI_INSPECT, ERR_NOSPC, 0, 0);
        return;
    }
    if !bytes.is_empty() {
        block_write(data_off, bytes);
    }
    let counts = u64::from(s.unique_clusters) | (u64::from(s.dedup_clusters) << 32);
    reply(CMD_OCI_INSPECT, ERR_SUCCESS, bytes.len() as u64, counts);
}

fn fs_oci_cat(
    requester: usize,
    ocim_path: &str,
    inner_len: usize,
    data_off: usize,
    max_len: usize,
    file_off: u32,
    ns: &MountNamespace,
) {
    if inner_len == 0 || inner_len > 255 {
        reply(CMD_OCI_CAT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let want = if max_len == 0 {
        FS_CONTENT_MAX
    } else {
        max_len.min(FS_CONTENT_MAX)
    };
    if data_off > sos_services::store_protocol::MEGAPAGE - want {
        reply(CMD_OCI_CAT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut inner_buf = [0u8; 255];
    block_read(PATH2_OFF, &mut inner_buf[..inner_len]);
    let Ok(inner_path) = core::str::from_utf8(&inner_buf[..inner_len]) else {
        reply(CMD_OCI_CAT, ERR_BADPATH, 0, 0);
        return;
    };

    let raw = match vfs_read_file_internal(requester, ocim_path, ns) {
        Ok(b) => b,
        Err(code) => {
            reply(CMD_OCI_CAT, code, 0, 0);
            return;
        }
    };
    let manifest = match OciErofsManifest::decode(&raw) {
        Ok(m) => m,
        Err(e) => {
            reply(CMD_OCI_CAT, oci_err_to_vfs(e), 0, 0);
            return;
        }
    };
    let reader = match ErofsReader::new(&manifest) {
        Ok(r) => r,
        Err(e) => {
            reply(CMD_OCI_CAT, oci_err_to_vfs(e), 0, 0);
            return;
        }
    };

    let mut out = vec![0u8; want];
    let store = StoreIpc::new();
    let (got, total_size) = match reader.read_file_at(inner_path, u64::from(file_off), &mut out, &store) {
        Ok(r) => r,
        Err(e) => {
            reply(CMD_OCI_CAT, oci_err_to_vfs(e), 0, 0);
            return;
        }
    };
    if got > 0 {
        block_write(data_off, &out[..got]);
    }
    reply(CMD_OCI_CAT, ERR_SUCCESS, got as u64, total_size);
}
