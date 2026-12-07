//! 双轨应用的 VFS 客户端，每个运行实例持有一个 SEND 句柄和按需分配的工作块。

use crate::{mm_protocol::CMD_ALLOC, pm_protocol::MM_PID, syscall, vfs_protocol::*};
use shared::{app_fs, Error, Message, HANDLE_RIGHT_SEND};

pub struct Client {
    slot: Option<usize>,
}

impl Client {
    pub const fn new() -> Self {
        Self { slot: None }
    }

    fn bind(&mut self) -> Result<usize, u32> {
        if let Some(slot) = self.slot {
            return Ok(slot);
        }
        let (err, slot) = syscall::handle_mint(VFS_PID, HANDLE_RIGHT_SEND);
        check(err)?;
        let mut alloc = Message::new();
        alloc.payload[0] = CMD_ALLOC;
        alloc.payload[8..16].copy_from_slice(&(app_fs::WORK_VA as u64).to_le_bytes());
        // MINT 可能复用本进程已有的同代槽。分配失败后下次仍复用该槽，退出时由内核释放。
        check(syscall::ipc_send(MM_PID, &alloc))?;
        let reply = receive(MM_PID, CMD_ALLOC)?;
        check(syscall::err_of(status(&reply) as usize))?;
        self.slot = Some(slot);
        Ok(slot)
    }

    pub fn read(&mut self, path: &[u8], out: &mut [u8]) -> Result<usize, u32> {
        self.fetch(CMD_READ, path, 0, 0, out)
    }

    /// 从文件偏移处读取，遇到 EOF 返回实际长度。
    pub fn read_at(&mut self, path: &[u8], offset: u32, out: &mut [u8]) -> Result<usize, u32> {
        if out.is_empty() {
            return Ok(0);
        }
        let len = out.len().min(app_fs::CAPACITY) as u32;
        self.fetch(CMD_READ, path, offset, len, out)
    }

    pub fn file_size(&mut self, path: &[u8]) -> Result<u64, u32> {
        let reply = self.request(CMD_STAT, path, &[], 0, 0)?;
        Ok(u64::from_le_bytes(
            reply.payload[16..24].try_into().unwrap(),
        ))
    }

    pub fn list(&mut self, path: &[u8], out: &mut [u8]) -> Result<usize, u32> {
        self.fetch(CMD_LS, path, 0, 0, out)
    }

    pub fn write(&mut self, path: &[u8], data: &[u8]) -> Result<usize, u32> {
        let reply = self.request(CMD_WRITE, path, data, 0, data.len() as u32)?;
        Ok(value(&reply))
    }

    fn fetch(
        &mut self,
        op: u8,
        path: &[u8],
        offset: u32,
        len: u32,
        out: &mut [u8],
    ) -> Result<usize, u32> {
        let reply = self.request(op, path, &[], offset, len)?;
        let n = value(&reply);
        let dest = out.get_mut(..n).ok_or(ERR_NOSPC)?;
        if n > app_fs::CAPACITY {
            return Err(ERR_NOSPC);
        }
        // VFS 已经回包，本次实例独占工作块，可读取其返回的有效前缀。
        unsafe {
            core::ptr::copy_nonoverlapping(
                (app_fs::WORK_VA + DATA_OFF) as *const u8,
                dest.as_mut_ptr(),
                n,
            )
        };
        Ok(n)
    }

    fn request(
        &mut self,
        op: u8,
        path: &[u8],
        data: &[u8],
        offset: u32,
        len: u32,
    ) -> Result<Message, u32> {
        app_fs::check_path(path)?;
        if data.len() > app_fs::CAPACITY {
            return Err(ERR_NOSPC);
        }
        let slot = self.bind()?;
        // 路径按显式长度传递，VFS 根据真实发送者定位同一个工作块。
        unsafe {
            core::ptr::copy_nonoverlapping(
                path.as_ptr(),
                (app_fs::WORK_VA + PATH_OFF) as *mut u8,
                path.len(),
            );
            core::ptr::copy_nonoverlapping(
                data.as_ptr(),
                (app_fs::WORK_VA + DATA_OFF) as *mut u8,
                data.len(),
            );
        }
        let mut msg = Message::new();
        msg.payload[0] = op;
        msg.payload[16..20].copy_from_slice(&(path.len() as u32).to_le_bytes());
        msg.payload[24..28].copy_from_slice(&len.to_le_bytes());
        msg.payload[28..32].copy_from_slice(&offset.to_le_bytes());
        check(syscall::handle_send(slot, &msg))?;
        let reply = receive(VFS_PID, op)?;
        match status(&reply) {
            0 => Ok(reply),
            err => Err(err),
        }
    }
}

fn value(msg: &Message) -> usize {
    u64::from_le_bytes(msg.payload[8..16].try_into().unwrap()) as usize
}

fn status(msg: &Message) -> u32 {
    u32::from_le_bytes(msg.payload[4..8].try_into().unwrap())
}

fn receive(pid: usize, op: u8) -> Result<Message, u32> {
    loop {
        let mut msg = Message::new();
        check(syscall::ipc_recv(&mut msg))?;
        if msg.sender as usize == pid && msg.payload[0] == op {
            return Ok(msg);
        }
    }
}

fn check(err: Error) -> Result<(), u32> {
    match err {
        Error::Success => Ok(()),
        Error::NoFreeSlot | Error::QueueFull | Error::NoSpace => Err(ERR_NOSPC),
        Error::CapDenied | Error::CapExpired => Err(ERR_CAP_DENIED),
        Error::InvalidArg => Err(ERR_INVALID_ARG),
        _ => Err(ERR_STORE),
    }
}
