//! Cordis 风格声明式装配图收敛引擎（纯逻辑，支持宿主机单测与 `service-assembler` 复用）。
//!
//! 核心语义：
//! - **Peer-dependency 绑定**：包声明依赖键 `d_keys` 与提供键 `p_keys`，由装配图与环境共同决议；
//! - **系统服务优先**：查找 `d_key` 时优先绑定已注册系统进程服务（`KIND_PROC`），其次绑定图内包（`KIND_ASM_ENTRY`）；
//! - **增量收敛（Incremental Reconciliation）**：对比新旧装配图，未变更且未受上游替换波及的子树保持原状不重装；
//! - **逆向依赖先撤（Dependent-First Withdrawal）**：提供者移除或更新时，先停用依赖闭包再注销提供键；
//! - **L-Raise 失败隔离**：条目依赖缺失或注册失败时回滚已注册提供键并标记 `failed`，同修订不自动重试。

use crate::asm_protocol::{MAX_ENTRIES, MAX_KEYS, REALM_DEFAULT};
use crate::reg_protocol::{ProviderEntry, KIND_ASM_ENTRY, KIND_PROC};
use crate::store_protocol::ASM_PID;
use shared::Error;

/// 单条依赖绑定记录。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub d_key: u32,
    pub kind: u32,
    pub pid: usize,
    pub provider: u32,
    pub used: bool,
}

pub const EMPTY_BINDING: Binding = Binding {
    d_key: 0,
    kind: 0,
    pid: 0,
    provider: 0,
    used: false,
};

/// 装配图实例化条目状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: u32,
    pub slot: u8,
    pub pkg_rev: [u8; 32],
    pub realm: u32,
    pub present: bool,
    pub p_keys: [u32; MAX_KEYS],
    pub p_count: usize,
    pub reg: [bool; MAX_KEYS],
    pub d_keys: [u32; MAX_KEYS],
    pub d_count: usize,
    pub bind: [Binding; MAX_KEYS],
    pub failed: bool,
    pub inactive: bool,
}

pub const EMPTY_ENTRY: Entry = Entry {
    name: 0,
    slot: 0,
    pkg_rev: [0; 32],
    realm: 0,
    present: false,
    p_keys: [0; MAX_KEYS],
    p_count: 0,
    reg: [false; MAX_KEYS],
    d_keys: [0; MAX_KEYS],
    d_count: 0,
    bind: [EMPTY_BINDING; MAX_KEYS],
    failed: false,
    inactive: false,
};

/// 已解析包描述符（装载准入输入）。
#[derive(Clone, Copy, Debug, Default)]
pub struct PkgDesc {
    pub name: u32,
    pub slot: u8,
    pub pkg_rev: [u8; 32],
    pub p_keys: [u32; MAX_KEYS],
    pub p_count: usize,
    pub d_keys: [u32; MAX_KEYS],
    pub d_count: usize,
}

/// 统一键空间操作抽象（目标机经 IPC-REG 实现，宿主机单测注入内存表）。
pub trait KeyRegistry {
    fn register_asm(&mut self, key: u32) -> bool;
    fn dereg_asm(&mut self, key: u32) -> bool;
    fn lookup(&self, key: u32) -> Option<(usize, u32)>;
    fn bind_dep(&mut self, key: u32, dep_pid: usize) -> bool;
    fn unbind_dep(&mut self, key: u32, dep_pid: usize);
}

pub fn active_mask(entries: &[Entry; MAX_ENTRIES]) -> u32 {
    entries
        .iter()
        .filter(|e| e.present && !e.failed && !e.inactive)
        .fold(0, |mask, e| mask | 1u32 << e.slot)
}

/// 在同一条 REG 消息内提交提供键、订阅及绑定图。失败时调用者的两个表都未改动。
#[inline(never)]
pub fn publish_graph<const N: usize>(
    entries: &mut [Entry; MAX_ENTRIES],
    providers: &mut [ProviderEntry; N],
    desired: &[PkgDesc],
    strict: bool,
    before_publish: impl FnOnce(u32) -> Result<(), Error>,
) -> Result<u32, Error> {
    let mut next = *entries;
    let mut names = *providers;
    let mut reg = RegisteredKeys {
        table: &mut names,
        error: Error::NotFound,
    };
    reconcile_graph(&mut next, desired, ASM_PID, &mut reg).map_err(|_| Error::InvalidArg)?;
    let active = active_mask(&next);
    if strict && active.count_ones() as usize != desired.len() {
        return Err(reg.error);
    }
    // 部分装配时只保存已经提交的包。显式选择同一修订时可重新检查其依赖。
    for e in &mut next {
        if e.failed {
            *e = EMPTY_ENTRY;
        }
    }
    before_publish(active)?;
    *entries = next;
    *providers = names;
    Ok(active)
}

pub fn withdraw_registered(
    entries: &mut [Entry; MAX_ENTRIES],
    providers: &mut [ProviderEntry],
    pid: usize,
) {
    let mut reg = RegisteredKeys {
        table: providers,
        error: Error::NotFound,
    };
    withdraw_provider_pid(entries, pid, ASM_PID, &mut reg);
}

struct RegisteredKeys<'a> {
    table: &'a mut [ProviderEntry],
    error: Error,
}

impl KeyRegistry for RegisteredKeys<'_> {
    fn register_asm(&mut self, key: u32) -> bool {
        match ProviderEntry::update(self.table, key, ASM_PID as u32, KIND_ASM_ENTRY, |_| Ok(())) {
            Ok(()) => true,
            Err(err) => {
                self.error = err;
                false
            }
        }
    }
    fn dereg_asm(&mut self, key: u32) -> bool {
        ProviderEntry::remove_asm(self.table, key, ASM_PID as u32).is_ok()
    }
    fn lookup(&self, key: u32) -> Option<(usize, u32)> {
        self.table
            .iter()
            .find(|e| e.used && e.name == key)
            .map(|e| (e.owner as usize, e.kind))
    }
    fn bind_dep(&mut self, key: u32, dep_pid: usize) -> bool {
        if let Some(e) = self.table.iter_mut().find(|e| e.used && e.name == key) {
            match e.bind(dep_pid as u32) {
                Ok(()) => return true,
                Err(err) => self.error = err,
            }
        }
        false
    }
    fn unbind_dep(&mut self, key: u32, dep_pid: usize) {
        if let Some(e) = self.table.iter_mut().find(|e| e.used && e.name == key) {
            e.unbind(dep_pid as u32);
        }
    }
}

/// 求给定根集合在当前存活图内绑定上的传递反向依赖闭包。
pub fn dependent_closure(
    entries: &[Entry; MAX_ENTRIES],
    mut affected: [bool; MAX_ENTRIES],
) -> [bool; MAX_ENTRIES] {
    loop {
        let mut grew = false;
        for i in 0..MAX_ENTRIES {
            if !entries[i].present || affected[i] {
                continue;
            }
            if entries[i].bind.iter().any(|b| {
                b.used
                    && b.kind == KIND_ASM_ENTRY
                    && (0..MAX_ENTRIES).any(|provider| {
                        affected[provider]
                            && entries[provider].present
                            && entries[provider].name == b.provider
                    })
            }) {
                affected[i] = true;
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    affected
}

/// 查找提供给定 `key` 的活跃图内条目名。
pub fn provider_name_of(entries: &[Entry; MAX_ENTRIES], key: u32) -> u32 {
    for e in entries.iter() {
        if e.present && !e.failed && !e.inactive {
            for p in 0..e.p_count {
                if e.p_keys[p] == key && e.reg[p] {
                    return e.name;
                }
            }
        }
    }
    0
}

/// 提供进程退出时，其直接与间接消费者均停止发布。
pub fn withdraw_provider_pid<R: KeyRegistry>(
    entries: &mut [Entry; MAX_ENTRIES],
    provider_pid: usize,
    asm_pid: usize,
    reg: &mut R,
) {
    let roots = entries.map(|e| {
        e.bind
            .iter()
            .any(|b| b.used && b.kind == KIND_PROC && b.pid == provider_pid)
    });
    deactivate(entries, roots, asm_pid, reg);
}

/// 对目标装配图执行增量收敛，返回本次保持不动（untouched）的条目数。
pub fn reconcile_graph<R: KeyRegistry>(
    entries: &mut [Entry; MAX_ENTRIES],
    descs: &[PkgDesc],
    asm_pid: usize,
    reg: &mut R,
) -> Result<usize, &'static str> {
    if descs.len() > MAX_ENTRIES {
        return Err("too many graph entries");
    }
    // Preflight duplicate names and duplicate provider keys.
    for i in 0..descs.len() {
        if descs[..i].iter().any(|d| d.name == descs[i].name) {
            return Err("duplicate entry name");
        }
        for p in 0..descs[i].p_count {
            let key = descs[i].p_keys[p];
            if descs[i].p_keys[..p].contains(&key)
                || descs[..i]
                    .iter()
                    .any(|d| d.p_keys[..d.p_count].contains(&key))
            {
                return Err("duplicate provider key");
            }
        }
    }

    // 1. Remove entries absent from the new graph (dependents stop first).
    for i in 0..MAX_ENTRIES {
        if entries[i].present && !descs.iter().any(|d| d.name == entries[i].name) {
            let mut roots = [false; MAX_ENTRIES];
            roots[i] = true;
            deactivate(entries, roots, asm_pid, reg);
            entries[i] = EMPTY_ENTRY;
        }
    }

    // 2. Compute transitive closure of entries affected by revision replacements.
    let mut roots = [false; MAX_ENTRIES];
    for d in descs {
        if let Some(idx) = entries.iter().position(|e| e.present && e.name == d.name) {
            roots[idx] = entries[idx].pkg_rev != d.pkg_rev;
        }
    }
    deactivate(entries, roots, asm_pid, reg);

    // 3. Re-attach changed/new/recovered entries; skip untouched and L-Raise failed ones.
    let mut untouched = 0usize;
    let mut pending = (1usize << descs.len()) - 1;
    while pending != 0 {
        // 目录顺序只决定包身份。待装提供者先于消费者，循环依赖交由实际绑定失败路径处理。
        let ready = descs.iter().enumerate().position(|(i, d)| {
            pending & (1 << i) != 0
                && !descs.iter().enumerate().any(|(j, provider)| {
                    i != j
                        && pending & (1 << j) != 0
                        && d.d_keys[..d.d_count]
                            .iter()
                            .any(|key| provider.p_keys[..provider.p_count].contains(key))
                })
        });
        let index = ready.unwrap_or(pending.trailing_zeros() as usize);
        pending &= !(1 << index);
        let d = &descs[index];
        let candidate = entry_from_desc(d);
        match entries.iter().position(|e| e.present && e.name == d.name) {
            Some(idx) if entries[idx].pkg_rev == d.pkg_rev && entries[idx].failed => {
                untouched += 1;
            }
            Some(idx) if entries[idx].pkg_rev == d.pkg_rev && !entries[idx].inactive => {
                untouched += 1;
            }
            Some(idx)
                if entries[idx].pkg_rev == d.pkg_rev
                    && entries[idx].inactive
                    && !dependencies_ready(&candidate, reg) => {}
            Some(idx) => {
                entries[idx] = candidate;
                let _ = attach_entry(entries, idx, asm_pid, reg);
            }
            None => {
                let idx = entries
                    .iter()
                    .position(|e| !e.present)
                    .ok_or("entry table full")?;
                entries[idx] = candidate;
                let _ = attach_entry(entries, idx, asm_pid, reg);
            }
        }
    }
    Ok(untouched)
}

fn entry_from_desc(d: &PkgDesc) -> Entry {
    Entry {
        name: d.name,
        slot: d.slot,
        pkg_rev: d.pkg_rev,
        realm: REALM_DEFAULT,
        present: true,
        p_keys: d.p_keys,
        p_count: d.p_count,
        reg: [false; MAX_KEYS],
        d_keys: d.d_keys,
        d_count: d.d_count,
        bind: [EMPTY_BINDING; MAX_KEYS],
        failed: false,
        inactive: false,
    }
}

fn dependencies_ready<R: KeyRegistry>(entry: &Entry, reg: &R) -> bool {
    entry.d_keys[..entry.d_count]
        .iter()
        .all(|key| entry.p_keys[..entry.p_count].contains(key) || reg.lookup(*key).is_some())
}

fn deactivate<R: KeyRegistry>(
    entries: &mut [Entry; MAX_ENTRIES],
    roots: [bool; MAX_ENTRIES],
    asm_pid: usize,
    reg: &mut R,
) {
    let mut pending = dependent_closure(entries, roots);
    while let Some(first) = pending.iter().position(|pending| *pending) {
        let leaf = (0..MAX_ENTRIES).find(|&i| {
            pending[i]
                && !entries.iter().enumerate().any(|(j, e)| {
                    i != j
                        && pending[j]
                        && e.bind.iter().any(|b| {
                            b.used && b.kind == KIND_ASM_ENTRY && b.provider == entries[i].name
                        })
                })
        });
        let i = leaf.unwrap_or(first);
        pending[i] = false;
        entries[i].inactive = true;
        detach(entries, i, asm_pid, reg);
    }
}

fn attach_entry<R: KeyRegistry>(
    entries: &mut [Entry; MAX_ENTRIES],
    idx: usize,
    asm_pid: usize,
    reg: &mut R,
) -> bool {
    for p in 0..entries[idx].p_count {
        let key = entries[idx].p_keys[p];
        if !reg.register_asm(key) {
            l_raise(entries, idx, asm_pid, reg);
            return false;
        }
        entries[idx].reg[p] = true;
    }
    for d in 0..entries[idx].d_count {
        let key = entries[idx].d_keys[d];
        let Some((pid, kind)) = reg.lookup(key) else {
            l_raise(entries, idx, asm_pid, reg);
            return false;
        };
        if kind == KIND_PROC {
            if !reg.bind_dep(key, asm_pid) {
                l_raise(entries, idx, asm_pid, reg);
                return false;
            }
            entries[idx].bind[d] = Binding {
                d_key: key,
                kind: KIND_PROC,
                pid,
                provider: 0,
                used: true,
            };
        } else {
            let provider = provider_name_of(entries, key);
            if pid != asm_pid || provider == 0 {
                l_raise(entries, idx, asm_pid, reg);
                return false;
            }
            entries[idx].bind[d] = Binding {
                d_key: key,
                kind: KIND_ASM_ENTRY,
                pid,
                provider,
                used: true,
            };
        }
    }
    entries[idx].failed = false;
    entries[idx].inactive = false;
    true
}

fn l_raise<R: KeyRegistry>(
    entries: &mut [Entry; MAX_ENTRIES],
    idx: usize,
    asm_pid: usize,
    reg: &mut R,
) {
    detach(entries, idx, asm_pid, reg);
    entries[idx].failed = true;
    entries[idx].inactive = false;
}

fn detach<R: KeyRegistry>(
    entries: &mut [Entry; MAX_ENTRIES],
    idx: usize,
    asm_pid: usize,
    reg: &mut R,
) {
    let e = &mut entries[idx];
    for p in 0..e.p_count {
        if e.reg[p] {
            let _ = reg.dereg_asm(e.p_keys[p]);
            e.reg[p] = false;
        }
    }
    let previous = core::mem::replace(&mut e.bind, [EMPTY_BINDING; MAX_KEYS]);
    for b in previous.iter().filter(|b| b.used && b.kind == KIND_PROC) {
        if !entries.iter().any(|e| {
            e.bind
                .iter()
                .any(|other| other.used && other.d_key == b.d_key)
        }) {
            reg.unbind_dep(b.d_key, asm_pid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asm_protocol::{KEY_APP, KEY_BADK, KEY_CLI, KEY_LIB, KEY_MISS};
    use crate::store_protocol::{ASM_PID, NAME_STOR, ST_PID};

    struct MockReg {
        items: [(u32, usize, u32, bool); 16],
        subscriptions: [Option<u32>; MAX_KEYS],
        reject_bind: Option<u32>,
    }

    impl MockReg {
        fn new() -> Self {
            let mut m = Self {
                items: [(0, 0, 0, false); 16],
                subscriptions: [None; MAX_KEYS],
                reject_bind: None,
            };
            m.items[0] = (NAME_STOR, ST_PID, KIND_PROC, true);
            m
        }
    }

    impl KeyRegistry for MockReg {
        fn register_asm(&mut self, key: u32) -> bool {
            if let Some(owner) = self.lookup(key) {
                return owner == (ASM_PID, KIND_ASM_ENTRY);
            }
            for slot in &mut self.items {
                if !slot.3 {
                    *slot = (key, ASM_PID, KIND_ASM_ENTRY, true);
                    return true;
                }
            }
            false
        }

        fn dereg_asm(&mut self, key: u32) -> bool {
            for slot in &mut self.items {
                if slot.3 && slot.0 == key && slot.2 == KIND_ASM_ENTRY {
                    slot.3 = false;
                    return true;
                }
            }
            false
        }

        fn lookup(&self, key: u32) -> Option<(usize, u32)> {
            self.items
                .iter()
                .find(|s| s.3 && s.0 == key)
                .map(|s| (s.1, s.2))
        }

        fn bind_dep(&mut self, key: u32, _dep_pid: usize) -> bool {
            if self.reject_bind == Some(key) {
                return false;
            }
            if !self.subscriptions.contains(&Some(key)) {
                let empty = self.subscriptions.iter_mut().find(|s| s.is_none()).unwrap();
                *empty = Some(key);
            }
            true
        }
        fn unbind_dep(&mut self, key: u32, _dep_pid: usize) {
            if let Some(item) = self.subscriptions.iter_mut().find(|s| **s == Some(key)) {
                *item = None;
            }
        }
    }

    fn desc(name: u32, rev_byte: u8, p: &[u32], d: &[u32]) -> PkgDesc {
        let mut p_keys = [0; MAX_KEYS];
        let mut d_keys = [0; MAX_KEYS];
        p_keys[..p.len()].copy_from_slice(p);
        d_keys[..d.len()].copy_from_slice(d);
        PkgDesc {
            name,
            slot: 0,
            pkg_rev: [rev_byte; 32],
            p_keys,
            p_count: p.len(),
            d_keys,
            d_count: d.len(),
        }
    }

    #[test]
    fn cordis_reconcile_incremental_withdraw_lraise_and_sys_provider() {
        let mut entries = [EMPTY_ENTRY; MAX_ENTRIES];
        let mut reg = MockReg::new();

        let lib = desc(KEY_LIB, 1, &[KEY_LIB], &[]);
        let app_v1 = desc(KEY_APP, 2, &[KEY_APP], &[KEY_LIB]);
        let app_v2 = desc(KEY_APP, 3, &[KEY_APP], &[KEY_LIB]);
        let bad = desc(KEY_BADK, 4, &[KEY_BADK], &[KEY_MISS]);
        let cli = desc(KEY_CLI, 5, &[KEY_CLI], &[NAME_STOR]);

        // G1: assemble lib + app_v1
        assert_eq!(
            reconcile_graph(&mut entries, &[lib, app_v1], ASM_PID, &mut reg),
            Ok(0)
        );
        assert!(reg.lookup(KEY_LIB).is_some());
        assert!(reg.lookup(KEY_APP).is_some());

        // G2: upgrade app -> v2; lib stays untouched (1 untouched)
        assert_eq!(
            reconcile_graph(&mut entries, &[lib, app_v2], ASM_PID, &mut reg),
            Ok(1)
        );

        // G3: remove lib -> app becomes inactive and deregisters KEY_APP
        assert_eq!(
            reconcile_graph(&mut entries, &[app_v2], ASM_PID, &mut reg),
            Ok(0)
        );
        assert!(reg.lookup(KEY_LIB).is_none());
        assert!(reg.lookup(KEY_APP).is_none());
        assert!(entries
            .iter()
            .any(|e| e.present && e.name == KEY_APP && e.inactive));

        // G4: bad package triggers L-Raise rollback and marks failed
        assert_eq!(
            reconcile_graph(&mut entries, &[app_v2, bad], ASM_PID, &mut reg),
            Ok(0)
        );
        assert!(reg.lookup(KEY_BADK).is_none());
        assert!(entries
            .iter()
            .any(|e| e.present && e.name == KEY_BADK && e.failed));

        // G5: cli binds to system provider "stor", while failed bad package is not retried
        assert_eq!(
            reconcile_graph(&mut entries, &[app_v2, bad, cli], ASM_PID, &mut reg),
            Ok(1)
        );
        assert_eq!(reg.lookup(KEY_CLI), Some((ASM_PID, KIND_ASM_ENTRY)));
        assert!(reg.subscriptions.contains(&Some(NAME_STOR)));
    }

    #[test]
    fn cold_workspaces_resolve_reverse_order_and_withdraw_independently() {
        let graph = [
            desc(1, 1, &[KEY_APP], &[KEY_LIB]),
            desc(2, 2, &[KEY_BADK], &[KEY_MISS]),
            desc(3, 3, &[KEY_LIB], &[NAME_STOR]),
        ];
        let mut a = ([EMPTY_ENTRY; MAX_ENTRIES], MockReg::new());
        let mut b = ([EMPTY_ENTRY; MAX_ENTRIES], MockReg::new());
        for (entries, reg) in [&mut a, &mut b] {
            reconcile_graph(entries, &graph, ASM_PID, reg).unwrap();
            assert_eq!(provider_name_of(entries, KEY_APP), 1);
            assert_eq!(provider_name_of(entries, KEY_LIB), 3);
            assert!(reg.lookup(KEY_BADK).is_none());
        }
        withdraw_provider_pid(&mut a.0, ST_PID, ASM_PID, &mut a.1);
        for key in [KEY_APP, KEY_LIB] {
            assert!(a.1.lookup(key).is_none());
            assert!(b.1.lookup(key).is_some());
        }
        assert!(a.1.subscriptions.iter().all(Option::is_none));
    }

    #[test]
    fn failed_binding_rolls_back_provides_and_only_unused_subscriptions() {
        let mut entries = [EMPTY_ENTRY; MAX_ENTRIES];
        let mut reg = MockReg::new();
        reg.items[1] = (KEY_MISS, ST_PID + 1, KIND_PROC, true);
        reg.reject_bind = Some(KEY_MISS);
        let bad = desc(1, 1, &[KEY_BADK], &[NAME_STOR, KEY_MISS]);
        reconcile_graph(&mut entries, &[bad], ASM_PID, &mut reg).unwrap();
        assert!(reg.lookup(KEY_BADK).is_none());
        assert!(reg.subscriptions.iter().all(Option::is_none));

        let good = desc(2, 1, &[KEY_LIB], &[NAME_STOR]);
        let retry = desc(1, 2, &[KEY_BADK], &[NAME_STOR, KEY_MISS]);
        let conflict = desc(3, 1, &[KEY_CLI, NAME_STOR], &[]);
        reconcile_graph(&mut entries, &[good, retry, conflict], ASM_PID, &mut reg).unwrap();
        assert_eq!(reg.lookup(KEY_LIB), Some((ASM_PID, KIND_ASM_ENTRY)));
        assert_eq!(reg.lookup(NAME_STOR), Some((ST_PID, KIND_PROC)));
        assert!(reg.subscriptions.contains(&Some(NAME_STOR)));
        assert!(reg.lookup(KEY_BADK).is_none());
        assert!(reg.lookup(KEY_CLI).is_none());
    }

    #[test]
    fn complete_graph_commits_keys_subscriptions_and_selected_versions_together() {
        let mut entries = [EMPTY_ENTRY; MAX_ENTRIES];
        let mut table = [ProviderEntry::EMPTY; 4];
        ProviderEntry::update(&mut table, NAME_STOR, ST_PID as u32, KIND_PROC, |e| {
            e.bind(15)
        })
        .unwrap();
        let lib = PkgDesc {
            slot: 1,
            ..desc(1, 1, &[KEY_LIB], &[NAME_STOR])
        };
        let consumer = PkgDesc {
            slot: 31,
            ..desc(2, 1, &[KEY_APP], &[KEY_LIB])
        };
        let missing = PkgDesc {
            slot: 4,
            ..desc(1, 2, &[KEY_LIB], &[KEY_MISS])
        };
        let next = PkgDesc {
            slot: 5,
            ..desc(1, 3, &[KEY_LIB], &[NAME_STOR])
        };
        let unchanged = PkgDesc {
            slot: 2,
            ..desc(3, 1, &[KEY_CLI], &[])
        };
        let bad = PkgDesc {
            slot: 3,
            ..desc(4, 1, &[KEY_BADK], &[KEY_MISS])
        };
        let fill = PkgDesc {
            slot: 7,
            ..desc(4, 2, &[KEY_BADK], &[])
        };
        let mask = (1 << 31) | (1 << 2) | (1 << 1);
        assert_eq!(
            publish_graph(
                &mut entries,
                &mut table,
                &[consumer, lib, unchanged, bad],
                false, |_| Ok(())
            ),
            Ok(mask)
        );
        table
            .iter_mut()
            .find(|e| e.name == KEY_CLI)
            .unwrap()
            .bind(12)
            .unwrap();
        let old = (entries, table);
        assert_eq!(
            publish_graph(
                &mut entries,
                &mut table,
                &[consumer, missing, unchanged],
                true, |_| Ok(())
            ),
            Err(Error::NotFound)
        );
        assert_eq!((entries, table), old);
        assert_eq!(
            publish_graph(
                &mut entries,
                &mut table,
                &[consumer, next, unchanged, fill],
                true, |_| Ok(())
            ),
            Err(Error::NoFreeSlot)
        );
        assert_eq!((entries, table), old);
        let updated = (mask ^ (1 << 1)) | (1 << 5);
        let graph = [consumer, next, unchanged];
        assert_eq!(
            publish_graph(&mut entries, &mut table, &graph, true, |_| Err(Error::NoSpace)),
            Err(Error::NoSpace)
        );
        assert_eq!((entries, table), old);
        assert_eq!(
            publish_graph(&mut entries, &mut table, &graph, true, |_| Ok(())),
            Ok(updated)
        );
        let unaffected = table.iter().find(|e| e.name == KEY_CLI).unwrap();
        assert_eq!(&unaffected.deps[..unaffected.dep_count as usize], &[12]);
        let committed = (entries, table);
        assert_eq!(
            publish_graph(&mut entries, &mut table, &graph, true, |_| Ok(())),
            Ok(updated)
        );
        assert_eq!((entries, table), committed);
        assert_eq!(publish_graph(&mut entries, &mut table, &[], true, |_| Ok(())), Ok(0));
        assert_eq!(table.iter().filter(|e| e.used).count(), 1);
        assert_eq!(&table[0].deps[..table[0].dep_count as usize], &[15]);
        assert_eq!(
            publish_graph(&mut entries, &mut table, &graph, true, |_| Ok(())),
            Ok(updated)
        );
        withdraw_registered(&mut entries, &mut table, ST_PID);
        assert_eq!(active_mask(&entries), 1 << 2);
        assert!(table
            .iter()
            .all(|e| !e.used || ![KEY_APP, KEY_LIB].contains(&e.name)));
    }
}
