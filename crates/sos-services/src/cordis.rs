//! Cordis 风格多 Realm 声明式装配图收敛引擎（纯逻辑，支持宿主机单测与 `service-ipc-reg` 复用）。
//!
//! 核心语义：
//! - **Peer-dependency 绑定与 Realm 作用域**：包在指定 `realm`（`1..=15`）内声明提供键 `p_keys` 与依赖键 `d_keys`；
//! - **系统服务优先 + 同 Realm 优先 + 默认 Realm 回落**：查找 `d_key` 时依次绑定系统进程服务（`KIND_PROC`）→ 同 `realm` 图内包 → 默认主 `REALM_DEFAULT (1)` 图内包；
//! - **同 Realm 冲突拦截，跨 Realm 多版本共存**：同 `(name, realm)` 与同 `(p_key, realm)` 拒绝；不同 Realm 允许同名包及同提供键并存；
//! - **增量收敛（Incremental Reconciliation）**：对比新旧装配图，未变更且未受上游替换波及的子树保持原状不重装；
//! - **逆向依赖先撤（Dependent-First Withdrawal）**：提供者移除或更新时，先停用依赖闭包（含跨 Realm 回落消费者）再注销提供键；
//! - **L-Raise 失败隔离**：条目依赖缺失或注册失败时回滚已注册提供键并标记 `failed`，同修订不自动重试。

use crate::asm_protocol::{MAX_ENTRIES, MAX_KEYS, MAX_REALM, REALM_DEFAULT};
use crate::package_image::ActiveSelection;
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
    /// 提供者所在 Realm（`KIND_PROC` 为 `0`，`KIND_ASM_ENTRY` 为 `1..=15`）。
    pub provider_realm: u32,
    pub used: bool,
}

pub const EMPTY_BINDING: Binding = Binding {
    d_key: 0,
    kind: 0,
    pid: 0,
    provider: 0,
    provider_realm: 0,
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
    pub realm: u32,
    pub pkg_rev: [u8; 32],
    pub p_keys: [u32; MAX_KEYS],
    pub p_count: usize,
    pub d_keys: [u32; MAX_KEYS],
    pub d_count: usize,
}

/// 统一键空间操作抽象（目标机经 IPC-REG 实现，宿主机单测注入内存表）。
pub trait KeyRegistry {
    fn register_asm(&mut self, key: u32, realm: u32) -> bool;
    fn dereg_asm(&mut self, key: u32, realm: u32) -> bool;
    /// 返回 `(owner_pid, kind, resolved_realm)`（系统服务 `KIND_PROC` 的 `resolved_realm` 为 `0`）。
    fn lookup(&self, key: u32, realm: u32) -> Option<(usize, u32, u32)>;
    fn bind_dep(&mut self, key: u32, dep_pid: usize) -> bool;
    fn unbind_dep(&mut self, key: u32, dep_pid: usize);
}

/// 将全部活跃且未失败条目打包为规范 `ActiveSelection`。
pub fn active_selection(entries: &[Entry; MAX_ENTRIES]) -> ActiveSelection {
    let mut sel = ActiveSelection::EMPTY;
    for e in entries
        .iter()
        .filter(|e| e.present && !e.failed && !e.inactive)
    {
        let _ = sel.try_insert(e.slot as usize, e.realm);
    }
    sel
}

/// 在同一条 REG 消息内提交提供键、订阅及绑定图。失败时调用者的两个表都未改动。
#[inline(never)]
pub fn publish_graph<const N: usize>(
    entries: &mut [Entry; MAX_ENTRIES],
    providers: &mut [ProviderEntry; N],
    desired: &[PkgDesc],
    strict: bool,
    before_publish: impl FnOnce(ActiveSelection) -> Result<(), Error>,
) -> Result<ActiveSelection, Error> {
    let mut next = *entries;
    let mut names = *providers;
    let mut reg = RegisteredKeys {
        table: &mut names,
        error: Error::NotFound,
    };
    reconcile_graph(&mut next, desired, ASM_PID, &mut reg).map_err(|_| Error::InvalidArg)?;
    let active = active_selection(&next);
    if strict && active.len() != desired.len() {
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
    fn register_asm(&mut self, key: u32, realm: u32) -> bool {
        match ProviderEntry::update_in_realm(
            self.table,
            key,
            realm,
            ASM_PID as u32,
            KIND_ASM_ENTRY,
            |_| Ok(()),
        ) {
            Ok(()) => true,
            Err(err) => {
                self.error = err;
                false
            }
        }
    }
    fn dereg_asm(&mut self, key: u32, realm: u32) -> bool {
        ProviderEntry::remove_asm_in_realm(self.table, key, realm, ASM_PID as u32).is_ok()
    }
    fn lookup(&self, key: u32, realm: u32) -> Option<(usize, u32, u32)> {
        if let Some(e) = self
            .table
            .iter()
            .find(|e| e.used && e.name == key && e.kind == KIND_PROC)
        {
            return Some((e.owner as usize, KIND_PROC, 0));
        }
        if let Some(e) = self
            .table
            .iter()
            .find(|e| e.used && e.name == key && e.kind == KIND_ASM_ENTRY && e.realm == realm)
        {
            return Some((e.owner as usize, KIND_ASM_ENTRY, e.realm));
        }
        if realm != REALM_DEFAULT {
            if let Some(e) = self.table.iter().find(|e| {
                e.used && e.name == key && e.kind == KIND_ASM_ENTRY && e.realm == REALM_DEFAULT
            }) {
                return Some((e.owner as usize, KIND_ASM_ENTRY, REALM_DEFAULT));
            }
        }
        None
    }
    fn bind_dep(&mut self, key: u32, dep_pid: usize) -> bool {
        if let Some(e) = self
            .table
            .iter_mut()
            .find(|e| e.used && e.name == key && e.kind == KIND_PROC)
        {
            match e.bind(dep_pid as u32) {
                Ok(()) => return true,
                Err(err) => self.error = err,
            }
        }
        false
    }
    fn unbind_dep(&mut self, key: u32, dep_pid: usize) {
        if let Some(e) = self
            .table
            .iter_mut()
            .find(|e| e.used && e.name == key && e.kind == KIND_PROC)
        {
            e.unbind(dep_pid as u32);
        }
    }
}

/// 求给定根集合在当前存活图内绑定上的传递反向依赖闭包（按 `(provider, provider_realm)` 精确匹配）。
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
                            && entries[provider].realm == b.provider_realm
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

/// 查找在指定 `realm` 内提供给定 `key` 的活跃图内条目名。
pub fn provider_name_of(entries: &[Entry; MAX_ENTRIES], key: u32, realm: u32) -> u32 {
    for e in entries.iter() {
        if e.present && !e.failed && !e.inactive && e.realm == realm {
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
    // Preflight realm validity, per-realm duplicate names, and per-realm duplicate provider keys.
    for i in 0..descs.len() {
        let realm = descs[i].realm;
        if !(REALM_DEFAULT..=MAX_REALM).contains(&realm) {
            return Err("invalid realm");
        }
        if descs[..i]
            .iter()
            .any(|d| d.name == descs[i].name && d.realm == realm)
        {
            return Err("duplicate entry name");
        }
        for p in 0..descs[i].p_count {
            let key = descs[i].p_keys[p];
            if descs[i].p_keys[..p].contains(&key)
                || descs[..i]
                    .iter()
                    .any(|d| d.realm == realm && d.p_keys[..d.p_count].contains(&key))
            {
                return Err("duplicate provider key");
            }
        }
    }

    // 1. Remove entries absent from the new graph (dependents stop first).
    for i in 0..MAX_ENTRIES {
        if entries[i].present
            && !descs
                .iter()
                .any(|d| d.name == entries[i].name && d.realm == entries[i].realm)
        {
            let mut roots = [false; MAX_ENTRIES];
            roots[i] = true;
            deactivate(entries, roots, asm_pid, reg);
            entries[i] = EMPTY_ENTRY;
        }
    }

    // 2. Compute transitive closure of entries affected by revision replacements or newly introduced same-realm shadowing.
    let mut roots = [false; MAX_ENTRIES];
    for d in descs {
        if let Some(idx) = entries
            .iter()
            .position(|e| e.present && e.name == d.name && e.realm == d.realm)
        {
            let rev_changed = entries[idx].pkg_rev != d.pkg_rev;
            let fallback_shadowed = d.realm != REALM_DEFAULT
                && entries[idx].bind.iter().any(|b| {
                    b.used
                        && b.kind == KIND_ASM_ENTRY
                        && b.provider_realm == REALM_DEFAULT
                        && descs.iter().any(|cand| {
                            cand.realm == d.realm && cand.p_keys[..cand.p_count].contains(&b.d_key)
                        })
                });
            roots[idx] = rev_changed || fallback_shadowed;
        }
    }
    deactivate(entries, roots, asm_pid, reg);

    // 3. Re-attach changed/new/recovered entries; skip untouched and L-Raise failed ones.
    let mut untouched = 0usize;
    let mut pending = (1usize << descs.len()) - 1;
    while pending != 0 {
        // 目录顺序只决定包身份。同 Realm 或主 Realm 待装提供者先于消费者，循环依赖交由实际绑定失败路径处理。
        let ready = descs.iter().enumerate().position(|(i, d)| {
            pending & (1 << i) != 0
                && !descs.iter().enumerate().any(|(j, provider)| {
                    if i == j || pending & (1 << j) == 0 {
                        return false;
                    }
                    d.d_keys[..d.d_count].iter().any(|key| {
                        if !provider.p_keys[..provider.p_count].contains(key) {
                            return false;
                        }
                        if provider.realm == d.realm {
                            true
                        } else if d.realm != REALM_DEFAULT && provider.realm == REALM_DEFAULT {
                            !descs.iter().any(|same| {
                                same.realm == d.realm && same.p_keys[..same.p_count].contains(key)
                            })
                        } else {
                            false
                        }
                    })
                })
        });
        let index = ready.unwrap_or(pending.trailing_zeros() as usize);
        pending &= !(1 << index);
        let d = &descs[index];
        let candidate = entry_from_desc(d);
        match entries
            .iter()
            .position(|e| e.present && e.name == d.name && e.realm == d.realm)
        {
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
        realm: d.realm,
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
    entry.d_keys[..entry.d_count].iter().all(|key| {
        entry.p_keys[..entry.p_count].contains(key) || reg.lookup(*key, entry.realm).is_some()
    })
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
                            b.used
                                && b.kind == KIND_ASM_ENTRY
                                && b.provider == entries[i].name
                                && b.provider_realm == entries[i].realm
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
    let realm = entries[idx].realm;
    for p in 0..entries[idx].p_count {
        let key = entries[idx].p_keys[p];
        if !reg.register_asm(key, realm) {
            l_raise(entries, idx, asm_pid, reg);
            return false;
        }
        entries[idx].reg[p] = true;
    }
    for d in 0..entries[idx].d_count {
        let key = entries[idx].d_keys[d];
        let Some((pid, kind, resolved_realm)) = reg.lookup(key, realm) else {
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
                provider_realm: 0,
                used: true,
            };
        } else {
            let provider = provider_name_of(entries, key, resolved_realm);
            if pid != asm_pid || provider == 0 {
                l_raise(entries, idx, asm_pid, reg);
                return false;
            }
            entries[idx].bind[d] = Binding {
                d_key: key,
                kind: KIND_ASM_ENTRY,
                pid,
                provider,
                provider_realm: resolved_realm,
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
    let realm = e.realm;
    for p in 0..e.p_count {
        if e.reg[p] {
            let _ = reg.dereg_asm(e.p_keys[p], realm);
            e.reg[p] = false;
        }
    }
    let previous = core::mem::replace(&mut e.bind, [EMPTY_BINDING; MAX_KEYS]);
    for b in previous.iter().filter(|b| b.used && b.kind == KIND_PROC) {
        if !entries.iter().any(|e| {
            e.bind
                .iter()
                .any(|other| other.used && other.kind == KIND_PROC && other.d_key == b.d_key)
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
        // (key, owner_pid, kind, realm, used)
        items: [(u32, usize, u32, u32, bool); 16],
        subscriptions: [Option<u32>; MAX_KEYS],
        reject_bind: Option<u32>,
    }

    impl MockReg {
        fn new() -> Self {
            let mut m = Self {
                items: [(0, 0, 0, 0, false); 16],
                subscriptions: [None; MAX_KEYS],
                reject_bind: None,
            };
            m.items[0] = (NAME_STOR, ST_PID, KIND_PROC, 0, true);
            m
        }
    }

    impl KeyRegistry for MockReg {
        fn register_asm(&mut self, key: u32, realm: u32) -> bool {
            if self
                .items
                .iter()
                .any(|s| s.4 && s.0 == key && s.2 == KIND_PROC)
            {
                return false;
            }
            if let Some(existing) = self
                .items
                .iter()
                .find(|s| s.4 && s.0 == key && s.2 == KIND_ASM_ENTRY && s.3 == realm)
            {
                return existing.1 == ASM_PID;
            }
            for slot in &mut self.items {
                if !slot.4 {
                    *slot = (key, ASM_PID, KIND_ASM_ENTRY, realm, true);
                    return true;
                }
            }
            false
        }

        fn dereg_asm(&mut self, key: u32, realm: u32) -> bool {
            for slot in &mut self.items {
                if slot.4 && slot.0 == key && slot.2 == KIND_ASM_ENTRY && slot.3 == realm {
                    slot.4 = false;
                    return true;
                }
            }
            false
        }

        fn lookup(&self, key: u32, realm: u32) -> Option<(usize, u32, u32)> {
            if let Some(s) = self
                .items
                .iter()
                .find(|s| s.4 && s.0 == key && s.2 == KIND_PROC)
            {
                return Some((s.1, KIND_PROC, 0));
            }
            if let Some(s) = self
                .items
                .iter()
                .find(|s| s.4 && s.0 == key && s.2 == KIND_ASM_ENTRY && s.3 == realm)
            {
                return Some((s.1, KIND_ASM_ENTRY, s.3));
            }
            if realm != REALM_DEFAULT {
                if let Some(s) = self
                    .items
                    .iter()
                    .find(|s| s.4 && s.0 == key && s.2 == KIND_ASM_ENTRY && s.3 == REALM_DEFAULT)
                {
                    return Some((s.1, KIND_ASM_ENTRY, REALM_DEFAULT));
                }
            }
            None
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

    fn desc_in(name: u32, realm: u32, rev_byte: u8, p: &[u32], d: &[u32]) -> PkgDesc {
        let mut p_keys = [0; MAX_KEYS];
        let mut d_keys = [0; MAX_KEYS];
        p_keys[..p.len()].copy_from_slice(p);
        d_keys[..d.len()].copy_from_slice(d);
        PkgDesc {
            name,
            slot: 0,
            realm,
            pkg_rev: [rev_byte; 32],
            p_keys,
            p_count: p.len(),
            d_keys,
            d_count: d.len(),
        }
    }

    fn desc(name: u32, rev_byte: u8, p: &[u32], d: &[u32]) -> PkgDesc {
        desc_in(name, REALM_DEFAULT, rev_byte, p, d)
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
        assert!(reg.lookup(KEY_LIB, REALM_DEFAULT).is_some());
        assert!(reg.lookup(KEY_APP, REALM_DEFAULT).is_some());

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
        assert!(reg.lookup(KEY_LIB, REALM_DEFAULT).is_none());
        assert!(reg.lookup(KEY_APP, REALM_DEFAULT).is_none());
        assert!(entries
            .iter()
            .any(|e| e.present && e.name == KEY_APP && e.inactive));

        // G4: bad package triggers L-Raise rollback and marks failed
        assert_eq!(
            reconcile_graph(&mut entries, &[app_v2, bad], ASM_PID, &mut reg),
            Ok(0)
        );
        assert!(reg.lookup(KEY_BADK, REALM_DEFAULT).is_none());
        assert!(entries
            .iter()
            .any(|e| e.present && e.name == KEY_BADK && e.failed));

        // G5: cli binds to system provider "stor", while failed bad package is not retried
        assert_eq!(
            reconcile_graph(&mut entries, &[app_v2, bad, cli], ASM_PID, &mut reg),
            Ok(1)
        );
        assert_eq!(
            reg.lookup(KEY_CLI, REALM_DEFAULT),
            Some((ASM_PID, KIND_ASM_ENTRY, REALM_DEFAULT))
        );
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
            assert_eq!(provider_name_of(entries, KEY_APP, REALM_DEFAULT), 1);
            assert_eq!(provider_name_of(entries, KEY_LIB, REALM_DEFAULT), 3);
            assert!(reg.lookup(KEY_BADK, REALM_DEFAULT).is_none());
        }
        withdraw_provider_pid(&mut a.0, ST_PID, ASM_PID, &mut a.1);
        for key in [KEY_APP, KEY_LIB] {
            assert!(a.1.lookup(key, REALM_DEFAULT).is_none());
            assert!(b.1.lookup(key, REALM_DEFAULT).is_some());
        }
        assert!(a.1.subscriptions.iter().all(Option::is_none));
    }

    #[test]
    fn failed_binding_rolls_back_provides_and_only_unused_subscriptions() {
        let mut entries = [EMPTY_ENTRY; MAX_ENTRIES];
        let mut reg = MockReg::new();
        reg.items[1] = (KEY_MISS, ST_PID + 1, KIND_PROC, 0, true);
        reg.reject_bind = Some(KEY_MISS);
        let bad = desc(1, 1, &[KEY_BADK], &[NAME_STOR, KEY_MISS]);
        reconcile_graph(&mut entries, &[bad], ASM_PID, &mut reg).unwrap();
        assert!(reg.lookup(KEY_BADK, REALM_DEFAULT).is_none());
        assert!(reg.subscriptions.iter().all(Option::is_none));

        let good = desc(2, 1, &[KEY_LIB], &[NAME_STOR]);
        let retry = desc(1, 2, &[KEY_BADK], &[NAME_STOR, KEY_MISS]);
        let conflict = desc(3, 1, &[KEY_CLI, NAME_STOR], &[]);
        reconcile_graph(&mut entries, &[good, retry, conflict], ASM_PID, &mut reg).unwrap();
        assert_eq!(
            reg.lookup(KEY_LIB, REALM_DEFAULT),
            Some((ASM_PID, KIND_ASM_ENTRY, REALM_DEFAULT))
        );
        assert_eq!(
            reg.lookup(NAME_STOR, REALM_DEFAULT),
            Some((ST_PID, KIND_PROC, 0))
        );
        assert!(reg.subscriptions.contains(&Some(NAME_STOR)));
        assert!(reg.lookup(KEY_BADK, REALM_DEFAULT).is_none());
        assert!(reg.lookup(KEY_CLI, REALM_DEFAULT).is_none());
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
        let expected_first = ActiveSelection::from_pairs([(1, 1), (2, 1), (31, 1)]).unwrap();
        assert_eq!(
            publish_graph(
                &mut entries,
                &mut table,
                &[consumer, lib, unchanged, bad],
                false,
                |_| Ok(())
            ),
            Ok(expected_first)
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
                true,
                |_| Ok(())
            ),
            Err(Error::NotFound)
        );
        assert_eq!((entries, table), old);
        assert_eq!(
            publish_graph(
                &mut entries,
                &mut table,
                &[consumer, next, unchanged, fill],
                true,
                |_| Ok(())
            ),
            Err(Error::NoFreeSlot)
        );
        assert_eq!((entries, table), old);
        let updated = ActiveSelection::from_pairs([(2, 1), (5, 1), (31, 1)]).unwrap();
        let graph = [consumer, next, unchanged];
        assert_eq!(
            publish_graph(&mut entries, &mut table, &graph, true, |_| {
                Err(Error::NoSpace)
            }),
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
        assert_eq!(
            publish_graph(&mut entries, &mut table, &[], true, |_| Ok(())),
            Ok(ActiveSelection::EMPTY)
        );
        assert_eq!(table.iter().filter(|e| e.used).count(), 1);
        assert_eq!(&table[0].deps[..table[0].dep_count as usize], &[15]);
        assert_eq!(
            publish_graph(&mut entries, &mut table, &graph, true, |_| Ok(())),
            Ok(updated)
        );
        withdraw_registered(&mut entries, &mut table, ST_PID);
        assert_eq!(
            active_selection(&entries),
            ActiveSelection::from_pairs([(2, 1)]).unwrap()
        );
        assert!(table
            .iter()
            .all(|e| !e.used || ![KEY_APP, KEY_LIB].contains(&e.name)));
    }

    #[test]
    fn multi_realm_coexistence_fallback_conflict_and_rollback() {
        let mut entries = [EMPTY_ENTRY; MAX_ENTRIES];
        let mut table = [ProviderEntry::EMPTY; 16];
        ProviderEntry::update(&mut table, NAME_STOR, ST_PID as u32, KIND_PROC, |_| Ok(())).unwrap();

        // count@1 provides KEY_LIB (depends on system NAME_STOR);
        // sum 2.0@1, sum 1.0@2, and community/sum 2.0@3 ALL provide KEY_APP and depend on KEY_LIB!
        let count_r1 = PkgDesc {
            slot: 1,
            ..desc_in(2, 1, 10, &[KEY_LIB], &[NAME_STOR])
        };
        let sum_r1 = PkgDesc {
            slot: 2,
            ..desc_in(1, 1, 20, &[KEY_APP], &[KEY_LIB])
        };
        let sum_r2 = PkgDesc {
            slot: 0,
            ..desc_in(1, 2, 11, &[KEY_APP], &[KEY_LIB])
        };
        let comm_sum_r3 = PkgDesc {
            slot: 3,
            ..desc_in(4, 3, 30, &[KEY_APP], &[KEY_LIB])
        };

        // 1. All 4 coexist cleanly (reverse order tests cross-realm topological ordering!).
        let expected = ActiveSelection::from_pairs([(1, 1), (2, 1), (0, 2), (3, 3)]).unwrap();
        assert_eq!(
            publish_graph(
                &mut entries,
                &mut table,
                &[comm_sum_r3, sum_r2, sum_r1, count_r1],
                true,
                |_| Ok(())
            ),
            Ok(expected)
        );
        // Verify each realm registered its own KEY_APP provider slot independently.
        for r in [1, 2, 3] {
            assert_eq!(provider_name_of(&entries, KEY_APP, r), if r == 3 { 4 } else { 1 });
            assert!(table
                .iter()
                .any(|e| e.used && e.name == KEY_APP && e.kind == KIND_ASM_ENTRY && e.realm == r));
        }

        // 2. Same-realm duplicate provider key (sum@1 + community/sum@1 both providing KEY_APP) MUST be rejected.
        let comm_sum_r1_clash = PkgDesc {
            realm: 1,
            ..comm_sum_r3
        };
        let snap = (entries, table);
        assert_eq!(
            publish_graph(
                &mut entries,
                &mut table,
                &[count_r1, sum_r1, comm_sum_r1_clash],
                true,
                |_| Ok(())
            ),
            Err(Error::InvalidArg)
        );
        assert_eq!((entries, table), snap);

        // 3. Same-realm duplicate entry name MUST be rejected.
        let dup_name_r1 = PkgDesc {
            slot: 0,
            ..desc_in(1, 1, 11, &[KEY_CLI], &[])
        };
        assert_eq!(
            publish_graph(
                &mut entries,
                &mut table,
                &[count_r1, sum_r1, dup_name_r1],
                true,
                |_| Ok(())
            ),
            Err(Error::InvalidArg)
        );
        assert_eq!((entries, table), snap);

        // 4. L-Raise rollback in @3 leaves @1 and @2 intact when strict=false, and rolls back atomically when strict=true.
        let broken_r3 = PkgDesc {
            slot: 5,
            ..desc_in(5, 3, 40, &[KEY_BADK], &[KEY_MISS])
        };
        assert_eq!(
            publish_graph(
                &mut entries,
                &mut table,
                &[count_r1, sum_r1, sum_r2, broken_r3],
                true,
                |_| Ok(())
            ),
            Err(Error::NotFound)
        );
        assert_eq!((entries, table), snap);

        // 5. Removing count@1 withdraws ALL dependents across @1, @2, and @3!
        assert_eq!(
            publish_graph(
                &mut entries,
                &mut table,
                &[sum_r1, sum_r2, comm_sum_r3],
                false,
                |_| Ok(())
            ),
            Ok(ActiveSelection::EMPTY)
        );
        assert!(table
            .iter()
            .all(|e| !e.used || e.kind == KIND_PROC));

        // 6. Same-realm provider in @2 takes priority over @1 fallback; upgrading @2 leaves @1 untouched!
        let lib_r1 = PkgDesc {
            slot: 1,
            ..desc_in(2, 1, 10, &[KEY_LIB], &[])
        };
        let lib_r2_v1 = PkgDesc {
            slot: 4,
            ..desc_in(2, 2, 12, &[KEY_LIB], &[])
        };
        let lib_r2_v2 = PkgDesc {
            slot: 5,
            ..desc_in(2, 2, 13, &[KEY_LIB], &[])
        };
        let mut reg = MockReg::new();
        assert_eq!(
            reconcile_graph(
                &mut entries,
                &[lib_r1, sum_r1, lib_r2_v1, sum_r2],
                ASM_PID,
                &mut reg
            ),
            Ok(0)
        );
        // sum_r2 must bind to lib_r2_v1 (provider_realm = 2), NOT lib_r1 (provider_realm = 1).
        let e_r2 = entries.iter().find(|e| e.present && e.realm == 2 && e.name == 1).unwrap();
        assert_eq!(e_r2.bind[0].provider_realm, 2);
        // Upgrade lib_r2_v1 -> lib_r2_v2: lib_r1 and sum_r1 stay completely untouched (2 untouched)!
        assert_eq!(
            reconcile_graph(
                &mut entries,
                &[lib_r1, sum_r1, lib_r2_v2, sum_r2],
                ASM_PID,
                &mut reg
            ),
            Ok(2)
        );
    }
}
