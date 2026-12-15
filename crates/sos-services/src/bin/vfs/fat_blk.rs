//! VirtIO-blk sector bounce driver and `FatFs` volume mounter for `/mnt/disk`.

use alloc::rc::Rc;
use core::cell::UnsafeCell;

use fs::fs_impls::fatfs::{fat_volume_lba, BlkIoError, BlkStorage, FatFs};
use fs::vfs::{FsRef, VfsError};
use shared::{Error, Message};
use sos_services::blk_protocol::{
    BLK_PID, BLOCK_SIZE, CMD_READ as BLK_CMD_READ, CMD_SIZE as BLK_CMD_SIZE,
    CMD_WRITE as BLK_CMD_WRITE, DISK_ID_OFF_RW, DISK_ID_OFF_SIZE, DISK_VIRTIO,
    ERR_SUCCESS as BLK_OK,
};
use sos_services::console::{klog as putstr, klog_dec as putdec};
use sos_services::syscall;
use sos_services::vfs_protocol::VFS_CACHE_VA;

use super::ipc::{payload_u32, payload_u64, send_msg_mut, wait_service_reply};
use super::store_ipc::vfs_pool_hpa;

const VFS_FAT_BOUNCE_OFF: usize = 0x1F_0000;
const VFS_FAT_BOUNCE_VA: usize = sos_services::bump::HEAP_ARENA_VA + VFS_FAT_BOUNCE_OFF;

enum FatProbe {
    Unprobed,
    Absent,
    Present(FsRef),
}

struct FatSlot(UnsafeCell<FatProbe>);
unsafe impl Sync for FatSlot {}
static FAT: FatSlot = FatSlot(UnsafeCell::new(FatProbe::Unprobed));

#[inline]
fn bounce_off() -> u32 {
    VFS_FAT_BOUNCE_OFF as u32
}

fn fat_read512(lba: u64, buf: &mut [u8]) -> Result<(), BlkIoError> {
    if buf.len() != BLOCK_SIZE {
        return Err(BlkIoError::Io);
    }
    let hpa = vfs_pool_hpa();
    if hpa == 0 || hpa == VFS_CACHE_VA {
        return Err(BlkIoError::Io);
    }
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = BLK_CMD_READ;
    msg.payload[4..12].copy_from_slice(&lba.to_le_bytes());
    msg.payload[12..20].copy_from_slice(&(hpa as u64).to_le_bytes());
    msg.payload[20..24].copy_from_slice(&bounce_off().to_le_bytes());
    msg.payload[DISK_ID_OFF_RW..DISK_ID_OFF_RW + 4].copy_from_slice(&DISK_VIRTIO.to_le_bytes());
    if syscall::ipc_send(BLK_PID, msg) != Error::Success {
        return Err(BlkIoError::Io);
    }
    let rep = wait_service_reply(BLK_PID, BLK_CMD_READ);
    if payload_u32(&rep, 4) != BLK_OK {
        return Err(BlkIoError::Io);
    }
    let src = unsafe { core::slice::from_raw_parts(VFS_FAT_BOUNCE_VA as *const u8, BLOCK_SIZE) };
    buf.copy_from_slice(src);
    Ok(())
}

fn fat_write512(lba: u64, buf: &[u8]) -> Result<(), BlkIoError> {
    if buf.len() != BLOCK_SIZE {
        return Err(BlkIoError::Io);
    }
    let hpa = vfs_pool_hpa();
    if hpa == 0 || hpa == VFS_CACHE_VA {
        return Err(BlkIoError::Io);
    }
    let dst = unsafe { core::slice::from_raw_parts_mut(VFS_FAT_BOUNCE_VA as *mut u8, BLOCK_SIZE) };
    dst.copy_from_slice(buf);
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = BLK_CMD_WRITE;
    msg.payload[4..12].copy_from_slice(&lba.to_le_bytes());
    msg.payload[12..20].copy_from_slice(&(hpa as u64).to_le_bytes());
    msg.payload[20..24].copy_from_slice(&bounce_off().to_le_bytes());
    msg.payload[DISK_ID_OFF_RW..DISK_ID_OFF_RW + 4].copy_from_slice(&DISK_VIRTIO.to_le_bytes());
    if syscall::ipc_send(BLK_PID, msg) != Error::Success {
        return Err(BlkIoError::Io);
    }
    let rep = wait_service_reply(BLK_PID, BLK_CMD_WRITE);
    if payload_u32(&rep, 4) != BLK_OK {
        return Err(BlkIoError::Io);
    }
    Ok(())
}

/// Probe and mount `disk_id=1` (`FatFs`) once if present in this workspace.
/// Caches `Absent` when `nsectors == 0` so `ws2+` workspaces incur zero repeated `BLK_CMD_SIZE` IPCs.
pub fn ensure_fat_fs() -> Result<Option<FsRef>, VfsError> {
    match unsafe { &*FAT.0.get() } {
        FatProbe::Present(fs) => return Ok(Some(fs.clone())),
        FatProbe::Absent => return Ok(None),
        FatProbe::Unprobed => {}
    }
    let hpa = vfs_pool_hpa();
    if hpa == 0 || hpa == VFS_CACHE_VA {
        putstr("[sos-services] service-vfs: fatfs mount refused: VFS_HPA missing\n");
        return Err(VfsError::Backend);
    }
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = BLK_CMD_SIZE;
    msg.payload[DISK_ID_OFF_SIZE..DISK_ID_OFF_SIZE + 4]
        .copy_from_slice(&DISK_VIRTIO.to_le_bytes());
    if syscall::ipc_send(BLK_PID, msg) != Error::Success {
        return Err(VfsError::Backend);
    }
    let rep = wait_service_reply(BLK_PID, BLK_CMD_SIZE);
    if payload_u32(&rep, 4) != BLK_OK {
        return Err(VfsError::Backend);
    }
    let nsectors = payload_u64(&rep, 8);
    if nsectors == 0 {
        unsafe { *FAT.0.get() = FatProbe::Absent };
        return Ok(None);
    }
    let mut sec0 = [0u8; 512];
    if fat_read512(0, &mut sec0).is_err() {
        return Err(VfsError::Backend);
    }
    let base = fat_volume_lba(&sec0);
    let vis = nsectors.saturating_sub(base);
    if vis == 0 {
        return Err(VfsError::Backend);
    }
    let storage = BlkStorage::new(vis, base, fat_read512, Some(fat_write512));
    let fs: FsRef = Rc::new(FatFs::mount(storage)?);
    unsafe { *FAT.0.get() = FatProbe::Present(fs.clone()) };
    putstr("[service-vfs] fatfs mounted /mnt/disk (disk_id=1, ");
    putdec(vis as usize);
    putstr(" sectors, part lba ");
    putdec(base as usize);
    putstr(")\n");
    Ok(Some(fs))
}
