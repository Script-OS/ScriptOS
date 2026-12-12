//! PM 按进程保存实际启动修订（含目录槽位与 Realm 实例上下文），按 Workspace 和包名称保存敏感区租约。

use crate::{cap_protocol::CAP_SAFE_ACCESS, package_image::MAX_CANDIDATES};
use shared::{Error, MAX_PROCS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppPackage {
    pub id: u32,
    pub caps: u32,
    pub slot: u8,
    pub realm: u8,
}

impl AppPackage {
    pub const fn new(id: u32, caps: u32, slot: u8, realm: u8) -> Self {
        Self {
            id,
            caps,
            slot,
            realm,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Snapshot {
    pub caps: u32,
    pub package: Option<AppPackage>,
}

pub struct ProcessCaps {
    pub slots: [Snapshot; MAX_PROCS],
    safe_deadlines: [u64; MAX_CANDIDATES],
}

impl ProcessCaps {
    const EMPTY: Snapshot = Snapshot {
        caps: 0,
        package: None,
    };

    pub const fn new() -> Self {
        Self {
            slots: [Self::EMPTY; MAX_PROCS],
            safe_deadlines: [0; MAX_CANDIDATES],
        }
    }

    pub fn clear(&mut self, pid: usize) -> Option<u32> {
        let old = core::mem::replace(self.slots.get_mut(pid)?, Self::EMPTY);
        let id = old.package?.id;
        self.slots
            .iter()
            .all(|p| p.package.is_none_or(|other| other.id != id))
            .then_some(id)
    }

    /// 调用方已从不可变目录验证 id 是稳定名称标识。
    pub fn set_safe_deadline(&mut self, id: u32, deadline: u64) {
        self.safe_deadlines[id as usize - 1] = deadline;
    }

    pub fn safe_access(&self, package: AppPackage, now: u64) -> (Error, u64) {
        let deadline = self.safe_deadlines[package.id as usize - 1];
        if package.caps & CAP_SAFE_ACCESS == 0 || deadline == 0 {
            (Error::CapDenied, 0)
        } else if deadline <= now {
            (Error::CapExpired, deadline)
        } else {
            (Error::Success, deadline)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lease_follows_name_and_workspace_but_must_be_declared_by_running_revision() {
        let mut a = ProcessCaps::new();
        let b = ProcessCaps::new();
        let pkg = AppPackage::new(3, CAP_SAFE_ACCESS, 2, 1);
        a.set_safe_deadline(pkg.id, 100);
        assert_eq!(a.safe_access(pkg, 99), (Error::Success, 100));
        assert_eq!(a.safe_access(pkg, 100), (Error::CapExpired, 100));
        assert_eq!(
            a.safe_access(AppPackage { id: 2, ..pkg }, 99),
            (Error::CapDenied, 0)
        );
        assert_eq!(
            a.safe_access(AppPackage { caps: 0, ..pkg }, 99),
            (Error::CapDenied, 0)
        );
        assert_eq!(b.safe_access(pkg, 99), (Error::CapDenied, 0));
        a.set_safe_deadline(pkg.id, 0);
        assert_eq!(a.safe_access(pkg, 99), (Error::CapDenied, 0));
    }

    #[test]
    fn clear_returns_a_package_only_after_its_last_instance() {
        let mut caps = ProcessCaps::new();
        let pkg = AppPackage::new(3, CAP_SAFE_ACCESS, 2, 1);
        caps.slots[10].package = Some(pkg);
        caps.slots[11].package = Some(AppPackage { caps: 0, ..pkg });
        assert_eq!(caps.clear(10), None);
        caps.slots[10].package = Some(AppPackage { id: 1, ..pkg });
        assert_eq!(caps.clear(11), Some(3));
        assert_eq!(caps.clear(11), None);
        assert_eq!(caps.clear(10), Some(1));
    }

    #[test]
    fn distinct_source_ids_isolate_safe_leases_and_tmp_releases() {
        let mut caps = ProcessCaps::new();
        let official_sum = AppPackage::new(1, CAP_SAFE_ACCESS, 0, 1);
        let community_sum = AppPackage::new(4, CAP_SAFE_ACCESS, 3, 1);
        caps.set_safe_deadline(official_sum.id, 500);
        assert_eq!(caps.safe_access(official_sum, 100), (Error::Success, 500));
        assert_eq!(caps.safe_access(community_sum, 100), (Error::CapDenied, 0));

        caps.slots[9].package = Some(official_sum);
        caps.slots[10].package = Some(community_sum);
        assert_eq!(caps.clear(10), Some(community_sum.id));
        assert_eq!(caps.clear(9), Some(official_sum.id));
    }
}
