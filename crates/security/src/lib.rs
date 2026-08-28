//! ScriptOS capability 授权的纯规则。
//!
//! 本 crate 不保存用户数据库、不铸造 handle，也不持有任何内核对象。它只回答
//! 两类问题：一次使用是否仍落在既有授权上限内，以及 Restrict/Duplicate/
//! Delegate 派生出的授权是否确实只收窄。对象槽位、generation 和事务提交点
//! 属于 `sos-kernel`。

#![no_std]

/// 某个 object/interface 自己解释的 operation rights 位集。
///
/// 位的业务含义不在全系统共享；这里仅实现集合关系。把两个无关接口的 Rights
/// 相交没有语义，调用者必须先证明它们属于同一个 rights domain。
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rights(u64);

impl Rights {
    pub const NONE: Self = Self(0);

    pub const fn from_bits(bits: u64) -> Self {
        Self(bits)
    }

    pub const fn bits(self) -> u64 {
        self.0
    }

    pub const fn intersect(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    pub const fn contains(self, required: Self) -> bool {
        self.intersect(required).0 == required.0
    }

    pub const fn is_subset_of(self, ceiling: Self) -> bool {
        ceiling.contains(self)
    }
}

/// BootMonotonic 上的有限绝对时限。
///
/// ScriptOS 不定义“永不超时”值；`u64::MAX` 仍只是普通 tick。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deadline {
    pub ticks: u64,
    pub clock_epoch: u32,
}

impl Deadline {
    pub const fn new(ticks: u64, clock_epoch: u32) -> Self {
        Self { ticks, clock_epoch }
    }

    pub const fn is_not_later_than(self, ceiling: Self) -> Result<bool, ClockEpochMismatch> {
        if self.clock_epoch != ceiling.clock_epoch {
            return Err(ClockEpochMismatch);
        }
        Ok(self.ticks <= ceiling.ticks)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockEpochMismatch;

/// 撤销域和该域中签发时看到的 epoch。
///
/// `authority` 使两个无关 provider 的相同 epoch 数值不会被混为一谈。派生授权
/// 必须原样保留此 stamp；刷新只能由撤销域权威重新铸造 root grant。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RevocationStamp {
    pub authority: u64,
    pub epoch: u64,
}

impl RevocationStamp {
    pub const fn new(authority: u64, epoch: u64) -> Self {
        Self { authority, epoch }
    }
}

/// 可以沿 capability 链收窄的有限上限。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GrantBounds {
    pub rights: Rights,
    pub deadline: Deadline,
    /// exact `(HandleType, InterfaceRevision)` 定义的有限 operation budget。
    ///
    /// 不同 interface 的数值不能相加、比较或互换；CPU、内存与 I/O 等多维
    /// 资源由可信 CallContext/BudgetSet 单独记账，不压进这个标量。
    pub operation_budget_ceiling: u64,
    /// 还允许跨 protection boundary Delegate 的最大剩余层数。
    pub delegation_depth: u8,
}

impl GrantBounds {
    pub const fn new(
        rights: Rights,
        deadline: Deadline,
        operation_budget_ceiling: u64,
        delegation_depth: u8,
    ) -> Self {
        Self {
            rights,
            deadline,
            operation_budget_ceiling,
            delegation_depth,
        }
    }
}

/// 一个可放入 kernel handle entry 的机械授权上限。
///
/// 这不是 D70 的完整 `Grant(subject, resource, grantor, provenance, ...)`；这些
/// 身份与来源由可信 ExecutionContext/GrantSnapshot 提交边界绑定。把本类型叫
/// Ceiling 是为了禁止调用方拿缺少 provenance 的局部规则冒充完整授权事实。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GrantCeiling {
    pub bounds: GrantBounds,
    pub revocation: RevocationStamp,
}

impl GrantCeiling {
    pub const fn new(bounds: GrantBounds, revocation: RevocationStamp) -> Self {
        Self { bounds, revocation }
    }

    /// Restrict 和 same-process Duplicate 共用的派生规则。
    pub const fn restrict(self, requested: GrantBounds) -> Result<Self, NarrowError> {
        if !requested.rights.is_subset_of(self.bounds.rights) {
            return Err(NarrowError::RightsEscalation);
        }
        match requested.deadline.is_not_later_than(self.bounds.deadline) {
            Ok(true) => {}
            Ok(false) => return Err(NarrowError::DeadlineExtension),
            Err(_) => return Err(NarrowError::ClockEpochMismatch),
        }
        if requested.operation_budget_ceiling > self.bounds.operation_budget_ceiling {
            return Err(NarrowError::BudgetIncrease);
        }
        if requested.delegation_depth > self.bounds.delegation_depth {
            return Err(NarrowError::DelegationDepthIncrease);
        }
        Ok(Self {
            bounds: requested,
            revocation: self.revocation,
        })
    }

    /// 跨 protection boundary 的 Delegate 必须额外消耗至少一层深度。
    pub const fn delegate(self, requested: GrantBounds) -> Result<Self, NarrowError> {
        if self.bounds.delegation_depth == 0 {
            return Err(NarrowError::DelegationExhausted);
        }
        match self.restrict(requested) {
            Ok(child) if child.bounds.delegation_depth < self.bounds.delegation_depth => Ok(child),
            Ok(_) => Err(NarrowError::DelegationDepthIncrease),
            Err(error) => Err(error),
        }
    }

    /// Delegate the exact current ceiling while consuming one delegation level.
    ///
    /// This is for typed provider handoff where the source grant was already minted as the
    /// minimum authority and the wire must not duplicate its policy-owned bounds.
    pub const fn delegate_exact(self) -> Result<Self, NarrowError> {
        if self.bounds.delegation_depth == 0 {
            return Err(NarrowError::DelegationExhausted);
        }
        Ok(Self {
            bounds: GrantBounds::new(
                self.bounds.rights,
                self.bounds.deadline,
                self.bounds.operation_budget_ceiling,
                self.bounds.delegation_depth - 1,
            ),
            revocation: self.revocation,
        })
    }

    /// dispatch 前的固定成本授权检查。对象 generation/type 由 handle table
    /// 另行检查；本函数不产生任何 effect。
    pub const fn permits(
        self,
        required_rights: Rights,
        requested_deadline: Deadline,
        requested_operation_budget: u64,
        current_revocation: RevocationStamp,
    ) -> Result<(), GrantUseError> {
        if current_revocation.authority != self.revocation.authority
            || current_revocation.epoch != self.revocation.epoch
        {
            return Err(GrantUseError::Revoked);
        }
        if !self.bounds.rights.contains(required_rights) {
            return Err(GrantUseError::RightsDenied);
        }
        match requested_deadline.is_not_later_than(self.bounds.deadline) {
            Ok(true) => {}
            Ok(false) => return Err(GrantUseError::DeadlineExceeded),
            Err(_) => return Err(GrantUseError::ClockEpochMismatch),
        }
        if requested_operation_budget > self.bounds.operation_budget_ceiling {
            return Err(GrantUseError::BudgetExceeded);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NarrowError {
    RightsEscalation,
    ClockEpochMismatch,
    DeadlineExtension,
    BudgetIncrease,
    DelegationDepthIncrease,
    DelegationExhausted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantUseError {
    RightsDenied,
    ClockEpochMismatch,
    DeadlineExceeded,
    BudgetExceeded,
    Revoked,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> GrantCeiling {
        GrantCeiling::new(
            GrantBounds::new(Rights::from_bits(0b1111), Deadline::new(100, 7), 64, 3),
            RevocationStamp::new(9, 4),
        )
    }

    #[test]
    fn rights_are_plain_set_intersection() {
        let a = Rights::from_bits(0b1101);
        let b = Rights::from_bits(0b0111);
        assert_eq!(a.intersect(b), Rights::from_bits(0b0101));
        assert!(Rights::from_bits(0b0101).is_subset_of(a));
        assert!(!Rights::from_bits(0b0010).is_subset_of(a));
    }

    #[test]
    fn restrict_rejects_every_form_of_expansion() {
        let root = root();
        assert_eq!(
            root.restrict(GrantBounds::new(
                Rights::from_bits(0b1_1111),
                Deadline::new(90, 7),
                32,
                2,
            )),
            Err(NarrowError::RightsEscalation)
        );
        assert_eq!(
            root.restrict(GrantBounds::new(
                Rights::from_bits(1),
                Deadline::new(101, 7),
                32,
                2,
            )),
            Err(NarrowError::DeadlineExtension)
        );
        assert_eq!(
            root.restrict(GrantBounds::new(
                Rights::from_bits(1),
                Deadline::new(90, 8),
                32,
                2,
            )),
            Err(NarrowError::ClockEpochMismatch)
        );
        assert_eq!(
            root.restrict(GrantBounds::new(
                Rights::from_bits(1),
                Deadline::new(90, 7),
                65,
                2,
            )),
            Err(NarrowError::BudgetIncrease)
        );
    }

    #[test]
    fn exact_delegate_preserves_bounds_and_consumes_one_level() {
        let parent = root();
        let child = parent.delegate_exact().unwrap();
        assert_eq!(child.bounds.rights, parent.bounds.rights);
        assert_eq!(child.bounds.deadline, parent.bounds.deadline);
        assert_eq!(
            child.bounds.operation_budget_ceiling,
            parent.bounds.operation_budget_ceiling
        );
        assert_eq!(child.bounds.delegation_depth, 2);
        assert_eq!(child.revocation, parent.revocation);
        assert_eq!(
            GrantCeiling::new(
                GrantBounds::new(Rights::from_bits(1), Deadline::new(1, 1), 1, 0),
                RevocationStamp::new(1, 1),
            )
            .delegate_exact(),
            Err(NarrowError::DelegationExhausted)
        );
    }

    #[test]
    fn derived_grant_preserves_revocation_stamp() {
        let child = root()
            .restrict(GrantBounds::new(
                Rights::from_bits(0b0011),
                Deadline::new(80, 7),
                16,
                1,
            ))
            .unwrap();
        assert_eq!(child.revocation, RevocationStamp::new(9, 4));
    }

    #[test]
    fn delegate_consumes_depth_and_cannot_refresh_it() {
        let child = root()
            .delegate(GrantBounds::new(
                Rights::from_bits(0b0011),
                Deadline::new(80, 7),
                16,
                2,
            ))
            .unwrap();
        assert_eq!(child.bounds.delegation_depth, 2);
        assert_eq!(
            root().delegate(root().bounds),
            Err(NarrowError::DelegationDepthIncrease)
        );
        let exhausted = GrantCeiling::new(
            GrantBounds::new(Rights::from_bits(1), Deadline::new(10, 1), 1, 0),
            RevocationStamp::new(1, 1),
        );
        assert_eq!(
            exhausted.delegate(exhausted.bounds),
            Err(NarrowError::DelegationExhausted)
        );
    }

    #[test]
    fn use_checks_revocation_rights_deadline_and_budget() {
        let grant = root();
        assert_eq!(
            grant.permits(
                Rights::from_bits(0b0011),
                Deadline::new(90, 7),
                32,
                RevocationStamp::new(9, 4),
            ),
            Ok(())
        );
        assert_eq!(
            grant.permits(
                Rights::from_bits(1),
                Deadline::new(90, 7),
                1,
                RevocationStamp::new(9, 5),
            ),
            Err(GrantUseError::Revoked)
        );
        assert_eq!(
            grant.permits(
                Rights::from_bits(0b1_0000),
                Deadline::new(90, 7),
                1,
                RevocationStamp::new(9, 4),
            ),
            Err(GrantUseError::RightsDenied)
        );
    }
}
