//! `endpoint` —— 代际能力端点句柄（`EndpointHandle`）与受控零拷贝块租约（`BlockLease`）（ADR-T4）。
//!
//! 设计要点：
//! 1. **告别裸 PID 寻址**：用户态客户端通过 `service-ipc-reg` 的 `CMD_LOOKUP`（置位
//!    [`LOOKUP_FLAG_GRANT_HANDLE`]）按 4 字节服务标签获取单调收窄为 `HANDLE_RIGHT_SEND` 的内核能力句柄槽；
//! 2. **防 ABA 与监督树自愈重绑**：当目标系统服务崩溃并由 `service-pm` 原地重拉（PID 相同但内核 `generation`
//!    递增）时，旧句柄调用 `SYSCALL_HANDLE_SEND` 立即返回 `Error::InvalidPid`；[`EndpointHandle`] 自动销毁失效槽
//!    并重新向 `service-ipc-reg` 解析新代句柄重试一次；
//! 3. **受控零拷贝数据面（`BlockLease`）**：客户端在线协议上以 [`BlockLease::WIRE_GPA_CALLER_LEASE`]（`0`）
//!    表达自身持有的 2MiB 工作块租约，绝不向业务服务暴露或伪造任意物理页帧号（HPA/GPA）。

use crate::reg_protocol::CMD_LOOKUP;
use crate::store_protocol::MEGAPAGE;
use shared::Error;

/// `CMD_LOOKUP` 请求/回复标志（编码于 `payload[1]`）：
/// - 请求置位：请求 `service-ipc-reg` 将目标 `KIND_PROC` 服务的 `HANDLE_RIGHT_SEND` 句柄转授进调用方句柄表；
/// - 回复置位：`payload[20..24]` 携带已转授进调用方句柄表的 `handle_slot`（`u32 LE`）。
pub const LOOKUP_FLAG_GRANT_HANDLE: u8 = 1 << 0;

/// 受控零拷贝 2MiB 块租约切片描述符（ADR-T4）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockLease {
    pub offset: u32,
    pub len: u32,
}

impl BlockLease {
    /// 客户端在线协议上代表“映射真实 IPC 发送方自身持有的 2MiB 工作块租约”的零物理地址哨兵。
    pub const WIRE_GPA_CALLER_LEASE: u64 = 0;

    pub const fn new(offset: u32, len: u32) -> Self {
        Self { offset, len }
    }

    /// 校验租约切片完整落在单个 2MiB 共享工作块边界内（防止 `offset + len` 溢出越界）。
    pub const fn validate_in_2m(self) -> Result<Self, Error> {
        let end = (self.offset as u64) + (self.len as u64);
        if end <= MEGAPAGE as u64 {
            Ok(self)
        } else {
            Err(Error::InvalidArg)
        }
    }
}

/// `CMD_LOOKUP` 解析结果（兼容传统只读 PID 查询与 `ADR-T4` 能力句柄委托）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LookupBinding {
    pub owner_pid: usize,
    pub kind: u32,
    pub delegated_slot: Option<usize>,
}

/// 编码携带 `LOOKUP_FLAG_GRANT_HANDLE` 的服务发现请求。
pub fn encode_lookup_handle_req(payload: &mut [u8; 32], service_tag: u32) {
    *payload = [0u8; 32];
    payload[0] = CMD_LOOKUP;
    payload[1] = LOOKUP_FLAG_GRANT_HANDLE;
    payload[4..8].copy_from_slice(&service_tag.to_le_bytes());
}

/// 编码 `CMD_LOOKUP` 回复（未委托句柄时保持 `payload[1] == 0`，100% 兼容 `call reg look <tag>`）。
pub fn encode_lookup_reply(
    payload: &mut [u8; 32],
    err: Error,
    owner_pid: u32,
    kind: u32,
    delegated_slot: Option<usize>,
) {
    *payload = [0u8; 32];
    payload[0] = CMD_LOOKUP;
    payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    if err == Error::Success {
        payload[8..16].copy_from_slice(&u64::from(owner_pid).to_le_bytes());
        payload[16..20].copy_from_slice(&kind.to_le_bytes());
        if let Some(slot) = delegated_slot {
            payload[1] = LOOKUP_FLAG_GRANT_HANDLE;
            payload[20..24].copy_from_slice(&(slot as u32).to_le_bytes());
        }
    }
}

/// 解码 `CMD_LOOKUP` 回复。
pub fn decode_lookup_reply(payload: &[u8; 32]) -> Result<LookupBinding, Error> {
    if payload[0] != CMD_LOOKUP {
        return Err(Error::InvalidArg);
    }
    let code = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
    if code > Error::BrokenPipe as usize {
        return Err(Error::InvalidArg);
    }
    let err = shared::error_from_code(code);
    if err != Error::Success {
        return Err(err);
    }
    let owner_pid = u64::from_le_bytes([
        payload[8],
        payload[9],
        payload[10],
        payload[11],
        payload[12],
        payload[13],
        payload[14],
        payload[15],
    ]) as usize;
    if owner_pid == 0 {
        return Err(Error::InvalidPid);
    }
    let kind = u32::from_le_bytes([payload[16], payload[17], payload[18], payload[19]]);
    let delegated_slot = if (payload[1] & LOOKUP_FLAG_GRANT_HANDLE) != 0 {
        Some(u32::from_le_bytes([payload[20], payload[21], payload[22], payload[23]]) as usize)
    } else {
        None
    };
    Ok(LookupBinding {
        owner_pid,
        kind,
        delegated_slot,
    })
}

/// 绑定内核 `(pid, generation, HANDLE_RIGHT_SEND)` 的类型化用户态端点句柄。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndpointHandle {
    pub tag: u32,
    pub slot: u16,
    pub target_pid: u16,
    pub bound: bool,
}

impl EndpointHandle {
    pub const fn unbound(tag: u32) -> Self {
        Self {
            tag,
            slot: 0,
            target_pid: 0,
            bound: false,
        }
    }

    pub const fn from_slot(tag: u32, slot: usize, target_pid: usize) -> Self {
        Self {
            tag,
            slot: slot as u16,
            target_pid: target_pid as u16,
            bound: true,
        }
    }

    #[inline]
    pub const fn is_bound(&self) -> bool {
        self.bound
    }

    #[inline]
    pub fn mark_stale(&mut self) -> Option<usize> {
        if self.bound {
            let old = self.slot as usize;
            self.slot = 0;
            self.target_pid = 0;
            self.bound = false;
            Some(old)
        } else {
            None
        }
    }

    /// 销毁当前内核句柄槽并重置为未绑定态。
    #[cfg(target_arch = "riscv64")]
    pub fn reset(&mut self) {
        if let Some(old_slot) = self.mark_stale() {
            let _ = crate::syscall::handle_drop(old_slot);
        }
    }

    /// 经 `service-ipc-reg` 按服务标签解析并获取 `HANDLE_RIGHT_SEND` 代际句柄（`reg_slot` 缓存指向 `IP_PID` 的句柄并在监督重生后自动刷新）。
    #[cfg(target_arch = "riscv64")]
    pub fn resolve_via_reg(&mut self, reg_slot: &mut Option<usize>) -> Result<usize, Error> {
        use crate::pm_protocol::IP_PID;
        use shared::{Message, HANDLE_RIGHT_SEND};

        self.reset();
        let mut req = Message::new();
        encode_lookup_handle_req(&mut req.payload, self.tag);

        let mut sent = false;
        for _ in 0..2 {
            let slot = match *reg_slot {
                Some(s) => s,
                None => {
                    let (merr, s) = crate::syscall::handle_mint(IP_PID, HANDLE_RIGHT_SEND);
                    if merr != Error::Success {
                        return Err(merr);
                    }
                    *reg_slot = Some(s);
                    s
                }
            };
            match crate::syscall::handle_send(slot, &req) {
                Error::Success => {
                    sent = true;
                    break;
                }
                Error::InvalidPid => {
                    let _ = crate::syscall::handle_drop(slot);
                    *reg_slot = None;
                }
                other => return Err(other),
            }
        }
        if !sent {
            return Err(Error::InvalidPid);
        }

        let mut rep = Message::new();
        loop {
            let rerr = crate::syscall::ipc_recv(&mut rep);
            if rerr != Error::Success {
                return Err(rerr);
            }
            if rep.sender as usize == IP_PID && rep.payload[0] == CMD_LOOKUP {
                break;
            }
        }
        let binding = decode_lookup_reply(&rep.payload)?;
        let slot = match binding.delegated_slot {
            Some(s) => s,
            None => {
                let (merr, s) =
                    crate::syscall::handle_mint(binding.owner_pid, HANDLE_RIGHT_SEND);
                if merr != Error::Success {
                    return Err(merr);
                }
                s
            }
        };
        *self = Self::from_slot(self.tag, slot, binding.owner_pid);
        Ok(binding.owner_pid)
    }

    /// 通过代际能力句柄发送消息；若目标服务已由 `service-pm` 监督重启导致旧代数失效（`Error::InvalidPid`），
    /// 自动重绑新代句柄并透明重发一次，返回当前代目标 PID 供 `Invoke` / `Stream` 匹配回复发送者。
    #[cfg(target_arch = "riscv64")]
    pub fn send_with_rebind(
        &mut self,
        reg_slot: &mut Option<usize>,
        msg: &shared::Message,
    ) -> Result<usize, Error> {
        if !self.bound {
            self.resolve_via_reg(reg_slot)?;
        }
        match crate::syscall::handle_send(self.slot as usize, msg) {
            Error::Success => Ok(self.target_pid as usize),
            Error::InvalidPid => {
                self.resolve_via_reg(reg_slot)?;
                let retry = crate::syscall::handle_send(self.slot as usize, msg);
                if retry == Error::Success {
                    Ok(self.target_pid as usize)
                } else {
                    Err(retry)
                }
            }
            other => Err(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reg_protocol::KIND_PROC;
    use crate::vfs_protocol::{NAME_VFS, VFS_PID};

    #[test]
    fn lookup_handle_wire_roundtrips_delegated_and_legacy_replies() {
        let mut req = [0xAAu8; 32];
        encode_lookup_handle_req(&mut req, NAME_VFS);
        assert_eq!(req[0], CMD_LOOKUP);
        assert_eq!(req[1], LOOKUP_FLAG_GRANT_HANDLE);
        assert_eq!(u32::from_le_bytes([req[4], req[5], req[6], req[7]]), NAME_VFS);

        // Delegated capability handle reply
        let mut rep = [0xFFu8; 32];
        encode_lookup_reply(&mut rep, Error::Success, VFS_PID as u32, KIND_PROC, Some(5));
        assert_eq!(rep[1], LOOKUP_FLAG_GRANT_HANDLE);
        assert_eq!(
            decode_lookup_reply(&rep),
            Ok(LookupBinding {
                owner_pid: VFS_PID,
                kind: KIND_PROC,
                delegated_slot: Some(5),
            })
        );

        // Legacy non-delegated reply keeps payload[1] == 0 and slot == None
        encode_lookup_reply(&mut rep, Error::Success, VFS_PID as u32, KIND_PROC, None);
        assert_eq!(rep[1], 0);
        assert_eq!(
            decode_lookup_reply(&rep),
            Ok(LookupBinding {
                owner_pid: VFS_PID,
                kind: KIND_PROC,
                delegated_slot: None,
            })
        );

        // Error reply
        encode_lookup_reply(&mut rep, Error::NotFound, 0, 0, None);
        assert_eq!(decode_lookup_reply(&rep), Err(Error::NotFound));
    }

    #[test]
    fn endpoint_handle_lifecycle_and_block_lease_bounds() {
        let mut ep = EndpointHandle::unbound(NAME_VFS);
        assert!(!ep.is_bound());
        assert_eq!(ep.mark_stale(), None);

        ep = EndpointHandle::from_slot(NAME_VFS, 3, VFS_PID);
        assert!(ep.is_bound());
        assert_eq!(ep.slot, 3);
        assert_eq!(ep.target_pid, VFS_PID as u16);
        assert_eq!(ep.mark_stale(), Some(3));
        assert!(!ep.is_bound());

        assert_eq!(BlockLease::WIRE_GPA_CALLER_LEASE, 0);
        assert!(BlockLease::new(0x1_8000, 4096).validate_in_2m().is_ok());
        assert!(BlockLease::new(MEGAPAGE as u32, 0).validate_in_2m().is_ok());
        assert_eq!(
            BlockLease::new(MEGAPAGE as u32 - 16, 32).validate_in_2m(),
            Err(Error::InvalidArg)
        );
        assert_eq!(
            BlockLease::new(u32::MAX, 16).validate_in_2m(),
            Err(Error::InvalidArg)
        );
    }
}
