//! Authority-free canonical invocation-policy producer schema.
//!
//! Package/interface tooling, Assembler and BootServiceSet machine policy use these records to
//! describe one complete operation set.  The records contain no ObjectRef, BootGeneration,
//! issuer, registry slot, capability or mutable runtime state.  A kernel authority must still
//! validate the complete set, bind its exact producer/generation and mint a `PolicySetSeal`.

use crate::kernel_abi::{
    HandleType, InvokeMode, OperationId, TransferMode, MAX_DESCRIPTOR_WORDS,
    MAX_HANDLE_ATTACHMENTS, MAX_INLINE_WORDS,
};

/// Existing dispatch-key discriminator for PM's exact UART initial plan. It is a policy
/// shape, not a wire field or an authority; IPC still checks the sealed namespace birth plan.
pub const PM_ORDINARY_UART_DISCRIMINATOR: u8 = 9;
/// Exact Terminal initial-plan policy, using the existing dispatch-key field.
pub const PM_ORDINARY_TERMINAL_DISCRIMINATOR: u8 = 10;
/// Endpoint-only PM Move tuples use one existing dispatch key per bounded attachment count.
pub const PM_ORDINARY_ENDPOINT_DISCRIMINATOR_BASE: u8 = 10;
pub const PM_ORDINARY_SHELL_DISCRIMINATOR:u8=18;
pub const PM_ORDINARY_FILE_DISCRIMINATOR:u8=19;
pub fn pm_user_initial_plan_discriminator(plan:crate::namespace::CoreInitialPlan)->Option<u8>{
    let shell=plan.entry_contract_id()==crate::shell_entry::ENTRY_ID;
    let file=plan.entry_contract_id()==crate::file_actions::ENTRY_ID;
    let environment=plan.entry_contract_id()==crate::environment_actions::ENTRY_ID;
    if !shell&&!file&&!environment{return None;}
    let specs=if shell{crate::shell_entry::initial_handle_specs()}else if environment{crate::environment_actions::initial_handle_specs()}else{crate::file_actions::initial_handle_specs()};
    let process=crate::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER|if shell{crate::kernel_abi::PROCESS_RIGHT_CREATE_BYTE_CHANNEL}else{0};
    let ns=crate::namespace::RIGHT_READ|crate::namespace::RIGHT_REPORT_NODE_READY|if shell{crate::namespace::RIGHT_USER_ACTION}else{0};
    if plan.process_self_slot()!=0||plan.namespace_slot()!=1||plan.process_self_rights()!=process||plan.namespace_rights()!=ns
        ||plan.extra_count()!=specs.len()||(0..specs.len()).any(|i|plan.extra(i)!=Some(specs[i])){return None;}
    // File cwd and Env Session use the same exact eight-Move kind/rights shape.
    // The actual Entry and sparse target slots were checked above; no new phase is needed.
    Some(if shell{PM_ORDINARY_SHELL_DISCRIMINATOR}else{PM_ORDINARY_FILE_DISCRIMINATOR})
}

pub fn pm_endpoint_initial_plan_discriminator(plan: crate::namespace::CoreInitialPlan) -> Option<u8> {
    let count = plan.moved_extra_count();
    if count == 0 || !(0..count).all(|index|
        plan.moved_extra(index).is_some_and(|extra| extra.kind == HandleType::Endpoint)) { return None; }
    Some(PM_ORDINARY_ENDPOINT_DISCRIMINATOR_BASE + count as u8)
}

const fn is_pm_endpoint_discriminator(phase: u8) -> bool {
    phase > PM_ORDINARY_ENDPOINT_DISCRIMINATOR_BASE
        && phase <= PM_ORDINARY_ENDPOINT_DISCRIMINATOR_BASE + crate::namespace::MAX_INITIAL_EXTRAS as u8
}

/// M1 bound for one complete interface operation set.
///
/// Registry capacity is separately bounded across all installed sets.  This per-set ceiling keeps
/// machine profiles and package contracts finite before they reach an authority owner.
/// Ordinary Header rev2: thirteen existing MM rules, ten exact phases, Query and Cancel.
/// This producer framing ceiling does not enlarge the runtime registry or caller budgets.
pub const MAX_INVOCATION_POLICY_RULES_PER_SET: usize = 25;

/// Fixed canonical encoding size of one validated rule profile.
pub const INVOCATION_POLICY_RULE_CANONICAL_BYTES: usize = 304;

/// Whether an operation executes with only the provider's own authority or on behalf of a sealed
/// upstream origin.  This is part of the interface contract, not caller-supplied payload.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvocationCallKind {
    Own = 0,
    Delegated = 1,
}

/// Closed terminal policy for MM-backed bulk Buffer custody.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BulkTerminalDisposition {
    NoBulk = 0,
    ReturnOnAnyTerminal = 1,
    RestoreOnProviderReplyElseRevoke = 2,
    /// A one-shot SystemSecret Move. Every terminal revokes both mappings and scrubs backing.
    ConsumeOnAnyTerminal = 3,
}

/// Compact canonical set of admitted attachment transfer modes.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationTransferModeSet(u8);

impl InvocationTransferModeSet {
    pub const NONE: Self = Self(0);
    pub const BORROW: Self = Self(1 << TransferMode::Borrow as u8);
    pub const MOVE: Self = Self(1 << TransferMode::Move as u8);
    pub const DELEGATE: Self = Self(1 << TransferMode::Delegate as u8);
    pub const DELEGATE_EXACT: Self = Self(1 << TransferMode::DelegateExact as u8);

    pub const fn from_bits(bits: u8) -> Option<Self> {
        if bits != 0 && bits & !0b1111 == 0 {
            Some(Self(bits))
        } else {
            None
        }
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, mode: TransferMode) -> bool {
        self.0 & (1 << mode as u8) != 0
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn is_well_formed(self) -> bool {
        self.0 != 0 && self.0 & !0b1111 == 0
    }
}

/// Authority-free resource reservation values selected by deployment policy.
///
/// These dimensions are independent ceilings and are never interchangeable.  The runtime kernel
/// converts them into its trusted accounting type only while installing an exact complete set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationBudgetProfile {
    pub cpu_ticks: u64,
    pub resident_pages: u64,
    pub io_bytes: u64,
    pub io_queue_entries: u64,
}

impl InvocationBudgetProfile {
    pub const fn new(
        cpu_ticks: u64,
        resident_pages: u64,
        io_bytes: u64,
        io_queue_entries: u64,
    ) -> Self {
        Self {
            cpu_ticks,
            resident_pages,
            io_bytes,
            io_queue_entries,
        }
    }

    pub const fn fits_within(self, limit: Self) -> bool {
        self.cpu_ticks <= limit.cpu_ticks
            && self.resident_pages <= limit.resident_pages
            && self.io_bytes <= limit.io_bytes
            && self.io_queue_entries <= limit.io_queue_entries
    }
}

/// Positional attachment shape and maximum grant admitted by one operation rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationAttachmentPolicyProfile {
    pub kind: HandleType,
    pub transfer_modes: InvocationTransferModeSet,
    pub maximum_rights: u64,
    pub maximum_operation_budget: u64,
    pub maximum_delegation_depth: u8,
}

impl InvocationAttachmentPolicyProfile {
    /// Canonical value required in every unused tail slot.
    pub const EMPTY: Self = Self {
        kind: HandleType::Endpoint,
        transfer_modes: InvocationTransferModeSet::NONE,
        maximum_rights: 0,
        maximum_operation_budget: 0,
        maximum_delegation_depth: 0,
    };

    pub const fn new(
        kind: HandleType,
        transfer_modes: InvocationTransferModeSet,
        maximum_rights: u64,
        maximum_operation_budget: u64,
        maximum_delegation_depth: u8,
    ) -> Self {
        Self {
            kind,
            transfer_modes,
            maximum_rights,
            maximum_operation_budget,
            maximum_delegation_depth,
        }
    }

    const fn is_well_formed(self) -> bool {
        self.transfer_modes.is_well_formed()
    }
}

/// Resource/accounting decision selected for one operation by machine or assembly policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationPolicyDecisionProfile {
    pub operation_units: u64,
    pub maximum_call_ticks: u64,
    pub reservation: InvocationBudgetProfile,
    pub per_origin_outstanding_limit: u32,
    pub per_origin_budget_limit: InvocationBudgetProfile,
    pub maximum_delegation_depth: u8,
    pub bulk_terminal_disposition: BulkTerminalDisposition,
}

impl InvocationPolicyDecisionProfile {
    pub const fn is_well_formed(self) -> bool {
        self.operation_units != 0
            && self.maximum_call_ticks != 0
            && self.reservation.cpu_ticks != 0
            && self.per_origin_outstanding_limit != 0
            && self.reservation.fits_within(self.per_origin_budget_limit)
    }
}

/// One canonical `(OperationId, InvokeMode, InvocationCallKind)` policy record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationPolicyRuleProfile {
    /// Ordinary MM phase 1..=8 or the PM typed-plan discriminator; zero is the base shape.
    pub ordinary_phase: u8,
    pub operation: OperationId,
    pub mode: InvokeMode,
    pub call_kind: InvocationCallKind,
    pub minimum_inline_words: u8,
    pub maximum_inline_words: u8,
    pub minimum_descriptor_words: u8,
    pub maximum_descriptor_words: u8,
    pub attachment_count: u8,
    pub attachments: [InvocationAttachmentPolicyProfile; MAX_HANDLE_ATTACHMENTS as usize],
    pub decision: InvocationPolicyDecisionProfile,
}

impl InvocationPolicyRuleProfile {
    pub const fn empty_attachments(
    ) -> [InvocationAttachmentPolicyProfile; MAX_HANDLE_ATTACHMENTS as usize] {
        [InvocationAttachmentPolicyProfile::EMPTY; MAX_HANDLE_ATTACHMENTS as usize]
    }

    pub const fn canonical_key(self) -> (u32,u8,u8) { (self.operation.0,self.mode as u8,self.call_kind as u8) }
    pub const fn dispatch_key(self) -> (u32,u8,u8,u8) { (self.operation.0,self.mode as u8,self.call_kind as u8,self.ordinary_phase) }

    pub const fn is_well_formed(self) -> bool {
        if self.operation.0 == 0
            || self.operation.0 >= 0xffff_ff00
            || !matches!(self.mode, InvokeMode::Start | InvokeMode::Send)
            || matches!(
                (self.mode, self.call_kind),
                (InvokeMode::Send, InvocationCallKind::Delegated)
            )
            || (self.ordinary_phase != 0
                && !(self.operation.0 == crate::process_service::START_ORDINARY.0
                    && (self.ordinary_phase == PM_ORDINARY_UART_DISCRIMINATOR
                        || self.ordinary_phase == PM_ORDINARY_TERMINAL_DISCRIMINATOR
                        || self.ordinary_phase == PM_ORDINARY_SHELL_DISCRIMINATOR
                        || self.ordinary_phase == PM_ORDINARY_FILE_DISCRIMINATOR
                        || is_pm_endpoint_discriminator(self.ordinary_phase)))
                && (self.ordinary_phase > 10 || self.operation.0 != 14
                || !matches!(self.mode, InvokeMode::Start) || !matches!(self.call_kind, InvocationCallKind::Own)
                || self.minimum_inline_words != 2 || self.maximum_inline_words != 2
                || self.minimum_descriptor_words != 3 || self.maximum_descriptor_words != 3))
            || self.minimum_inline_words > self.maximum_inline_words
            || self.maximum_inline_words > MAX_INLINE_WORDS
            || self.minimum_descriptor_words > self.maximum_descriptor_words
            || self.maximum_descriptor_words as u16 > MAX_DESCRIPTOR_WORDS
            || self.attachment_count > MAX_HANDLE_ATTACHMENTS
            || !self.decision.is_well_formed()
        {
            return false;
        }
        let count = self.attachment_count as usize;
        let mut index = 0;
        while index < count {
            let attachment = self.attachments[index];
            if !attachment.is_well_formed()
                || (matches!(self.mode, InvokeMode::Send)
                    && attachment.transfer_modes.contains(TransferMode::Borrow))
            {
                return false;
            }
            index += 1;
        }
        while index < self.attachments.len() {
            if !matches!(
                self.attachments[index],
                InvocationAttachmentPolicyProfile::EMPTY
            ) {
                return false;
            }
            index += 1;
        }
        self.bulk_shape_is_well_formed()
    }

    const fn bulk_shape_is_well_formed(self) -> bool {
        if crate::namespace::user_actions::is_operation(self.operation)
            && matches!(self.attachments[0].kind,HandleType::Namespace){
            if !matches!(self.mode,InvokeMode::Start)||!matches!(self.call_kind,InvocationCallKind::Own)
                ||self.minimum_inline_words!=2||self.maximum_inline_words!=2||self.minimum_descriptor_words!=0||self.maximum_descriptor_words!=0
                ||!matches!(self.decision.bulk_terminal_disposition,BulkTerminalDisposition::NoBulk){return false;}
            let expected=if self.operation.0==crate::namespace::USER_LOOKUP.0{2}else if self.operation.0==crate::namespace::USER_LAUNCH.0{6}else{1};
            if self.attachment_count!=expected{return false;}
            let mut i=0;while i<expected as usize{
                let a=self.attachments[i];let kind=match i{0=>HandleType::Namespace,1=>HandleType::Buffer,2=>HandleType::ByteSource,3|4=>HandleType::ByteSink,_=>HandleType::ServiceReference};
                let mode=if i<2{InvocationTransferModeSet::BORROW}else{InvocationTransferModeSet::MOVE};
                if a.kind as u16!=kind as u16||a.transfer_modes.bits()!=mode.bits()||a.maximum_rights!=if i==0{0}else if i==1{1}else{3}
                    ||a.maximum_operation_budget!=if i==0{0}else{1}||a.maximum_delegation_depth!=0{return false;}i+=1;
            }return true;
        }
        if self.ordinary_phase==PM_ORDINARY_SHELL_DISCRIMINATOR||self.ordinary_phase==PM_ORDINARY_FILE_DISCRIMINATOR{
            let shell=self.ordinary_phase==PM_ORDINARY_SHELL_DISCRIMINATOR;
            if self.operation.0!=crate::process_service::START_ORDINARY.0||!matches!(self.mode,InvokeMode::Start)||!matches!(self.call_kind,InvocationCallKind::Own)
                ||self.minimum_inline_words!=1||self.maximum_inline_words!=1||self.minimum_descriptor_words as usize!=crate::namespace::CORE_INITIAL_PLAN_WORDS
                ||self.maximum_descriptor_words!=self.minimum_descriptor_words||self.attachment_count!=8
                ||!matches!(self.decision.bulk_terminal_disposition,BulkTerminalDisposition::NoBulk){return false;}
            let mut i=0;while i<8{
                let a=self.attachments[i];let kind=match i{0=>HandleType::StartPermit,1=>HandleType::Namespace,2=>HandleType::ByteSource,3|4=>HandleType::ByteSink,7 if !shell=>HandleType::ServiceReference,_=>HandleType::Endpoint};
                let rights=match i{0=>0,1=>crate::namespace::RIGHT_READ|crate::namespace::RIGHT_REPORT_NODE_READY|if shell{crate::namespace::RIGHT_USER_ACTION}else{0},2..=4=>3,7 if !shell=>3,_=>crate::kernel_abi::ENDPOINT_RIGHT_INVOKE};
                if a.kind as u16!=kind as u16||a.transfer_modes.bits()!=InvocationTransferModeSet::MOVE.bits()||a.maximum_rights!=rights
                    ||a.maximum_operation_budget!=if i==0{0}else{1}||a.maximum_delegation_depth!=0{return false;}i+=1;
            }return true;
        }
        if is_pm_endpoint_discriminator(self.ordinary_phase) {
            if self.operation.0 != crate::process_service::START_ORDINARY.0
                || !matches!(self.mode, InvokeMode::Start) || !matches!(self.call_kind, InvocationCallKind::Own)
                || self.minimum_inline_words != 1 || self.maximum_inline_words != 1
                || self.minimum_descriptor_words as usize != crate::namespace::CORE_INITIAL_PLAN_WORDS
                || self.maximum_descriptor_words != self.minimum_descriptor_words
                || self.attachment_count != 2 + self.ordinary_phase - PM_ORDINARY_ENDPOINT_DISCRIMINATOR_BASE
                || !matches!(self.decision.bulk_terminal_disposition, BulkTerminalDisposition::NoBulk)
            { return false; }
            let namespace_rights = crate::namespace::RIGHT_READ | crate::namespace::RIGHT_REPORT_HANDOFF
                | crate::namespace::RIGHT_LAUNCH_NODE | crate::namespace::RIGHT_STOP_NODE
                | crate::namespace::RIGHT_REPORT_NODE_READY | crate::namespace::RIGHT_OBSERVE_NODE;
            let endpoint_rights = crate::kernel_abi::ENDPOINT_RIGHT_INVOKE | crate::kernel_abi::ENDPOINT_RIGHT_SEND
                | crate::kernel_abi::ENDPOINT_RIGHT_RECEIVE | crate::kernel_abi::ENDPOINT_RIGHT_WAIT_RECEIVE;
            let mut index = 0;
            while index < self.attachment_count as usize {
                let attachment = self.attachments[index];
                let kind = if index == 0 { HandleType::StartPermit }
                    else if index == 1 { HandleType::Namespace } else { HandleType::Endpoint };
                let rights = if index == 0 { 0 } else if index == 1 { namespace_rights } else { endpoint_rights };
                if attachment.kind as u16 != kind as u16
                    || attachment.transfer_modes.bits() != InvocationTransferModeSet::MOVE.bits()
                    || attachment.maximum_rights != rights
                    || (index < 2 && attachment.maximum_operation_budget != if index == 0 { 0 } else { 1 })
                    || (index >= 2 && attachment.maximum_operation_budget == 0)
                    || attachment.maximum_delegation_depth != 0 { return false; }
                index += 1;
            }
            return true;
        }
        if self.operation.0 == crate::process_service::START_ORDINARY.0
            && self.ordinary_phase == PM_ORDINARY_TERMINAL_DISCRIMINATOR {
            if self.operation.0 != crate::process_service::START_ORDINARY.0
                || !matches!(self.mode, InvokeMode::Start) || !matches!(self.call_kind, InvocationCallKind::Own)
                || self.minimum_inline_words != 1 || self.maximum_inline_words != 1
                || self.minimum_descriptor_words as usize != crate::namespace::CORE_INITIAL_PLAN_WORDS
                || self.maximum_descriptor_words != self.minimum_descriptor_words
                || self.attachment_count != 8
                || !matches!(self.decision.bulk_terminal_disposition, BulkTerminalDisposition::NoBulk)
            { return false; }
            let kinds = [HandleType::StartPermit, HandleType::Namespace, HandleType::ByteSource, HandleType::ByteSink,HandleType::Endpoint,HandleType::Endpoint,HandleType::Endpoint,HandleType::Endpoint];
            let rights = [0, crate::namespace::RIGHT_READ | crate::namespace::RIGHT_REPORT_NODE_READY,
                crate::byte_stream::BYTE_SOURCE_KNOWN_RIGHTS, crate::byte_stream::BYTE_SINK_KNOWN_RIGHTS,1,1,1,crate::kernel_abi::ENDPOINT_RIGHT_RECEIVE|crate::kernel_abi::ENDPOINT_RIGHT_WAIT_RECEIVE];
            let mut index = 0;
            while index < 8 {
                let attachment = self.attachments[index];
                if attachment.kind as u16 != kinds[index] as u16
                    || attachment.transfer_modes.bits() != InvocationTransferModeSet::MOVE.bits()
                    || attachment.maximum_rights != rights[index]
                    || attachment.maximum_operation_budget != if index == 0 { 0 } else { 1 }
                    || attachment.maximum_delegation_depth != 0
                { return false; }
                index += 1;
            }
            return true;
        }
        if self.operation.0 == crate::process_service::START_ORDINARY.0
            && self.ordinary_phase == PM_ORDINARY_UART_DISCRIMINATOR {
            if self.operation.0 != crate::process_service::START_ORDINARY.0
                || !matches!(self.mode, InvokeMode::Start) || !matches!(self.call_kind, InvocationCallKind::Own)
                || self.minimum_inline_words != 1 || self.maximum_inline_words != 1
                || self.minimum_descriptor_words as usize != crate::namespace::CORE_INITIAL_PLAN_WORDS
                || self.maximum_descriptor_words != self.minimum_descriptor_words
                || self.attachment_count != 5
                || !matches!(self.decision.bulk_terminal_disposition, BulkTerminalDisposition::NoBulk)
            { return false; }
            let kinds = [HandleType::StartPermit, HandleType::Namespace, HandleType::Endpoint,
                HandleType::ByteSink, HandleType::ByteSource];
            let rights = [0, crate::namespace::RIGHT_READ | crate::namespace::RIGHT_REPORT_NODE_READY,
                crate::kernel_abi::ENDPOINT_RIGHT_INVOKE, crate::byte_stream::BYTE_SINK_KNOWN_RIGHTS,
                crate::byte_stream::BYTE_SOURCE_KNOWN_RIGHTS];
            let mut index = 0;
            while index < 5 {
                let attachment = self.attachments[index];
                if attachment.kind as u16 != kinds[index] as u16
                    || attachment.transfer_modes.bits() != InvocationTransferModeSet::MOVE.bits()
                    || attachment.maximum_rights != rights[index]
                    || attachment.maximum_operation_budget != if index == 0 { 0 } else { 1 }
                    || attachment.maximum_delegation_depth != 0
                { return false; }
                index += 1;
            }
            return true;
        }
        if self.ordinary_phase != 0 {
            let control=self.attachments[0];
            if control.kind as u16 != HandleType::Buffer as u16 || control.transfer_modes.bits()!=InvocationTransferModeSet::BORROW.bits()
                || control.maximum_rights!=crate::kernel_abi::BUFFER_RIGHT_READ || control.maximum_operation_budget!=0 || control.maximum_delegation_depth!=0 {return false;}
            let no_bulk=self.decision.bulk_terminal_disposition as u8==BulkTerminalDisposition::NoBulk as u8;
            if self.ordinary_phase==1 || self.ordinary_phase==7 {return no_bulk && self.attachment_count==1;}
            if self.attachment_count!=2 {return false;}
            let data=self.attachments[1];
            if self.ordinary_phase==9 {return no_bulk&&data.kind as u16==HandleType::ServiceReference as u16&&data.transfer_modes.bits()==InvocationTransferModeSet::BORROW.bits()&&data.maximum_rights==1&&data.maximum_operation_budget==1&&data.maximum_delegation_depth==0;}
            if self.ordinary_phase==6 {return no_bulk && data.kind as u16==HandleType::Source as u16
                && data.transfer_modes.bits()==InvocationTransferModeSet::MOVE.bits() && data.maximum_rights==0 && data.maximum_operation_budget==0 && data.maximum_delegation_depth==0;}
            return self.decision.bulk_terminal_disposition as u8==BulkTerminalDisposition::ReturnOnAnyTerminal as u8
                && data.kind as u16==HandleType::Buffer as u16 && data.transfer_modes.bits()==InvocationTransferModeSet::BORROW.bits()
                && data.maximum_rights==crate::kernel_abi::BUFFER_RIGHT_READ && data.maximum_operation_budget==1 && data.maximum_delegation_depth==0;
        }
        // Namespace Read borrows a path control Buffer and its exact view handle.
        // The typed IPC path still checks the Namespace publication and actual grants.
        let path = self.attachments[0];
        let namespace = self.attachments[1];
        if self.operation.0 == crate::namespace::READ.0
            && matches!(self.mode, InvokeMode::Start)
            && matches!(self.call_kind, InvocationCallKind::Own)
            && self.minimum_inline_words == 2 && self.maximum_inline_words == 2
            && self.minimum_descriptor_words == 1 && self.maximum_descriptor_words == 1
            && self.attachment_count == 2
            && matches!(self.decision.bulk_terminal_disposition, BulkTerminalDisposition::NoBulk)
            && matches!(path.kind, HandleType::Buffer)
            && path.transfer_modes.bits() == InvocationTransferModeSet::BORROW.bits()
            && path.maximum_rights == crate::kernel_abi::BUFFER_RIGHT_READ
            && path.maximum_operation_budget == 0 && path.maximum_delegation_depth == 0
            && matches!(namespace.kind, HandleType::Namespace)
            && namespace.transfer_modes.bits() == InvocationTransferModeSet::BORROW.bits()
            && namespace.maximum_rights == 0 && namespace.maximum_operation_budget == 0
            && namespace.maximum_delegation_depth == 0
        {
            return true;
        }
        if self.operation.0 == crate::namespace::REPORT_HANDOFF.0
            && matches!(self.mode, InvokeMode::Start)
            && matches!(self.call_kind, InvocationCallKind::Own)
            && self.minimum_inline_words == 0 && self.maximum_inline_words == 0
            && self.minimum_descriptor_words == 0 && self.maximum_descriptor_words == 0
            && self.attachment_count == 1
            && matches!(self.decision.bulk_terminal_disposition, BulkTerminalDisposition::NoBulk)
            && matches!(path.kind, HandleType::Namespace)
            && path.transfer_modes.bits() == InvocationTransferModeSet::BORROW.bits()
            && path.maximum_rights == 0 && path.maximum_operation_budget == 0
            && path.maximum_delegation_depth == 0
        {
            return true;
        }
        // Original profiles identify real bulk at runtime; budget0 does not classify a Buffer.
        let mut buffer_policies=0u8;let disposition=self.decision.bulk_terminal_disposition as u8;let mut index=0;
        while index<self.attachment_count as usize {
            let attachment=self.attachments[index];
            if attachment.kind as u16==HandleType::Buffer as u16 {
                buffer_policies+=1;
                let transfer = if disposition == BulkTerminalDisposition::ConsumeOnAnyTerminal as u8 {
                    InvocationTransferModeSet::MOVE.bits()
                } else { InvocationTransferModeSet::BORROW.bits() };
                if attachment.transfer_modes.bits()!=transfer{return false;}
                if disposition == BulkTerminalDisposition::ConsumeOnAnyTerminal as u8
                    && (self.attachment_count != 1
                        || attachment.maximum_rights != crate::kernel_abi::BUFFER_RIGHT_READ | crate::kernel_abi::BUFFER_RIGHT_WRITE
                        || attachment.maximum_operation_budget != 1
                        || attachment.maximum_delegation_depth != 0) { return false; }
                if disposition==BulkTerminalDisposition::NoBulk as u8 && (self.attachment_count!=1 || attachment.maximum_rights!=crate::kernel_abi::BUFFER_RIGHT_READ || attachment.maximum_operation_budget!=0 || attachment.maximum_delegation_depth!=0){return false;}
            }index+=1;
        }
        match disposition {
            v if v==BulkTerminalDisposition::NoBulk as u8=>buffer_policies<=1,
            v if v==BulkTerminalDisposition::ReturnOnAnyTerminal as u8 || v==BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke as u8 || v==BulkTerminalDisposition::ConsumeOnAnyTerminal as u8=>buffer_policies==1,
            _=>false,
        }
    }

}

/// Validate one complete set before any authority-owned registry mutation.
pub const fn invocation_policy_rules_are_canonical(rules: &[InvocationPolicyRuleProfile]) -> bool {
    if rules.is_empty() || rules.len() > MAX_INVOCATION_POLICY_RULES_PER_SET {
        return false;
    }
    let mut index = 0;
    while index < rules.len() {
        if !rules[index].is_well_formed()
            || (index != 0 && !key_is_before(rules[index - 1], rules[index]))
        {
            return false;
        }
        index += 1;
    }
    true
}

/// Encode one rule for package identity, machine-policy identity and kernel registry hashing.
/// Reserved bytes are zero and all eight positional attachment slots are covered, including the
/// canonical empty tail.  Consumers must domain-separate the surrounding set and bind its count.
pub fn encode_invocation_policy_rule(
    rule: InvocationPolicyRuleProfile,
) -> Option<[u8; INVOCATION_POLICY_RULE_CANONICAL_BYTES]> {
    if !rule.is_well_formed() {
        return None;
    }
    let mut bytes = [0; INVOCATION_POLICY_RULE_CANONICAL_BYTES];
    bytes[0..4].copy_from_slice(&rule.operation.0.to_le_bytes());
    bytes[4] = rule.mode as u8;
    bytes[5] = rule.call_kind as u8;
    bytes[6] = rule.minimum_inline_words;
    bytes[7] = rule.maximum_inline_words;
    bytes[8] = rule.minimum_descriptor_words;
    bytes[9] = rule.maximum_descriptor_words;
    bytes[10] = rule.attachment_count;
    bytes[11] = rule.decision.bulk_terminal_disposition as u8;
    bytes[12] = rule.ordinary_phase;
    for (index, attachment) in rule.attachments.iter().copied().enumerate() {
        let offset = 16 + index * 24;
        bytes[offset..offset + 2].copy_from_slice(&(attachment.kind as u16).to_le_bytes());
        bytes[offset + 2] = attachment.transfer_modes.bits();
        bytes[offset + 4..offset + 12].copy_from_slice(&attachment.maximum_rights.to_le_bytes());
        bytes[offset + 12..offset + 20]
            .copy_from_slice(&attachment.maximum_operation_budget.to_le_bytes());
        bytes[offset + 20] = attachment.maximum_delegation_depth;
    }
    bytes[208..216].copy_from_slice(&rule.decision.operation_units.to_le_bytes());
    bytes[216..224].copy_from_slice(&rule.decision.maximum_call_ticks.to_le_bytes());
    encode_budget(&mut bytes[224..256], rule.decision.reservation);
    bytes[256..260].copy_from_slice(&rule.decision.per_origin_outstanding_limit.to_le_bytes());
    encode_budget(&mut bytes[260..292], rule.decision.per_origin_budget_limit);
    bytes[292] = rule.decision.maximum_delegation_depth;
    Some(bytes)
}

/// Decode one complete canonical rule. This accepts no alternate wire spelling:
/// the encoder round-trip below is the final canonicality check.
pub fn decode_invocation_policy_rule(bytes: &[u8]) -> Option<InvocationPolicyRuleProfile> {
    if bytes.len() != INVOCATION_POLICY_RULE_CANONICAL_BYTES || bytes[13..16] != [0; 3] {
        return None;
    }
    let mode = InvokeMode::from_raw(bytes[4])?;
    let call_kind = match bytes[5] {
        0 => InvocationCallKind::Own,
        1 => InvocationCallKind::Delegated,
        _ => return None,
    };
    let disposition = match bytes[11] {
        0 => BulkTerminalDisposition::NoBulk,
        1 => BulkTerminalDisposition::ReturnOnAnyTerminal,
        2 => BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke,
        3 => BulkTerminalDisposition::ConsumeOnAnyTerminal,
        _ => return None,
    };
    let mut attachments =
        [InvocationAttachmentPolicyProfile::EMPTY; MAX_HANDLE_ATTACHMENTS as usize];
    let mut index = 0;
    while index < attachments.len() {
        let offset = 16 + index * 24;
        if bytes[offset + 3] != 0 || bytes[offset + 21..offset + 24] != [0; 3] {
            return None;
        }
        let transfer_modes = if bytes[offset + 2] == 0 {
            if u16::from_le_bytes([bytes[offset], bytes[offset + 1]]) != HandleType::Endpoint as u16
                || bytes[offset + 4..offset + 21] != [0; 17]
            {
                return None;
            }
            InvocationTransferModeSet::NONE
        } else {
            InvocationTransferModeSet::from_bits(bytes[offset + 2])?
        };
        attachments[index] = InvocationAttachmentPolicyProfile {
            kind: HandleType::from_tag(u16::from_le_bytes([bytes[offset], bytes[offset + 1]]))?,
            transfer_modes,
            maximum_rights: read_u64(&bytes[offset + 4..offset + 12]),
            maximum_operation_budget: read_u64(&bytes[offset + 12..offset + 20]),
            maximum_delegation_depth: bytes[offset + 20],
        };
        index += 1;
    }
    let rule = InvocationPolicyRuleProfile {
        ordinary_phase: bytes[12],
            operation: OperationId(read_u32(&bytes[0..4])),
        mode,
        call_kind,
        minimum_inline_words: bytes[6],
        maximum_inline_words: bytes[7],
        minimum_descriptor_words: bytes[8],
        maximum_descriptor_words: bytes[9],
        attachment_count: bytes[10],
        attachments,
        decision: InvocationPolicyDecisionProfile {
            operation_units: read_u64(&bytes[208..216]),
            maximum_call_ticks: read_u64(&bytes[216..224]),
            reservation: decode_budget(&bytes[224..256]),
            per_origin_outstanding_limit: read_u32(&bytes[256..260]),
            per_origin_budget_limit: decode_budget(&bytes[260..292]),
            maximum_delegation_depth: bytes[292],
            bulk_terminal_disposition: disposition,
        },
    };
    if !rule.is_well_formed() {
        return None;
    }
    let encoded = encode_invocation_policy_rule(rule)?;
    (encoded.as_slice() == bytes).then_some(rule)
}

fn read_u32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes.try_into().unwrap())
}

fn read_u64(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(bytes.try_into().unwrap())
}

fn decode_budget(bytes: &[u8]) -> InvocationBudgetProfile {
    InvocationBudgetProfile::new(
        read_u64(&bytes[0..8]),
        read_u64(&bytes[8..16]),
        read_u64(&bytes[16..24]),
        read_u64(&bytes[24..32]),
    )
}

fn encode_budget(output: &mut [u8], budget: InvocationBudgetProfile) {
    output[0..8].copy_from_slice(&budget.cpu_ticks.to_le_bytes());
    output[8..16].copy_from_slice(&budget.resident_pages.to_le_bytes());
    output[16..24].copy_from_slice(&budget.io_bytes.to_le_bytes());
    output[24..32].copy_from_slice(&budget.io_queue_entries.to_le_bytes());
}

const fn key_is_before(
    left: InvocationPolicyRuleProfile,
    right: InvocationPolicyRuleProfile,
) -> bool {
    let left = left.dispatch_key();
    let right = right.dispatch_key();
    left.0 < right.0
        || (left.0 == right.0 && (left.1 < right.1 || (left.1 == right.1 && (left.2 < right.2
            || (left.2 == right.2 && left.3 < right.3 && (left.3 != 0
                || (left.0 == crate::process_service::START_ORDINARY.0
                    && (right.3 == PM_ORDINARY_UART_DISCRIMINATOR
                        || right.3 == PM_ORDINARY_TERMINAL_DISCRIMINATOR || right.3 == PM_ORDINARY_SHELL_DISCRIMINATOR || right.3 == PM_ORDINARY_FILE_DISCRIMINATOR
                        || is_pm_endpoint_discriminator(right.3)))))))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(operation: u32) -> InvocationPolicyRuleProfile {
        InvocationPolicyRuleProfile {
            ordinary_phase: 0,
            operation: OperationId(operation),
            mode: InvokeMode::Start,
            call_kind: InvocationCallKind::Own,
            minimum_inline_words: 0,
            maximum_inline_words: 2,
            minimum_descriptor_words: 0,
            maximum_descriptor_words: 1,
            attachment_count: 0,
            attachments: InvocationPolicyRuleProfile::empty_attachments(),
            decision: InvocationPolicyDecisionProfile {
                operation_units: 1,
                maximum_call_ticks: 100,
                reservation: InvocationBudgetProfile::new(10, 1, 0, 0),
                per_origin_outstanding_limit: 2,
                per_origin_budget_limit: InvocationBudgetProfile::new(20, 2, 0, 0),
                maximum_delegation_depth: 0,
                bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
            },
        }
    }

    #[test]
    fn bulk_terminal_disposition_has_closed_discriminants() {
        assert_eq!(BulkTerminalDisposition::NoBulk as u8, 0);
        assert_eq!(BulkTerminalDisposition::ReturnOnAnyTerminal as u8, 1);
        assert_eq!(
            BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke as u8,
            2
        );
    }

    #[test]
    fn consuming_secret_policy_round_trips_and_requires_one_move() {
        let mut profile = rule(19);
        profile.attachment_count = 1;
        profile.attachments[0] = InvocationAttachmentPolicyProfile::new(HandleType::Buffer,
            InvocationTransferModeSet::MOVE, crate::kernel_abi::BUFFER_RIGHT_READ | crate::kernel_abi::BUFFER_RIGHT_WRITE,
            1, 0);
        profile.decision.bulk_terminal_disposition = BulkTerminalDisposition::ConsumeOnAnyTerminal;
        assert!(profile.is_well_formed());
        let bytes = encode_invocation_policy_rule(profile).unwrap();
        assert_eq!(decode_invocation_policy_rule(&bytes), Some(profile));
        profile.attachments[0].transfer_modes = InvocationTransferModeSet::BORROW;
        assert!(!profile.is_well_formed());
    }

    #[test]
    fn complete_sets_require_strict_canonical_order() {
        assert!(invocation_policy_rules_are_canonical(&[rule(1), rule(2)]));
        assert!(!invocation_policy_rules_are_canonical(&[]));
        assert!(!invocation_policy_rules_are_canonical(&[rule(2), rule(1)]));
        assert!(!invocation_policy_rules_are_canonical(&[rule(1), rule(1)]));
    }

    #[test]
    fn namespace_handoff_opcode_does_not_restrict_other_interfaces_operation_four() {
        assert!(rule(crate::namespace::REPORT_HANDOFF.0).is_well_formed());
    }

    #[test]
    fn exact_delegate_has_an_independent_policy_bit() {
        let set = InvocationTransferModeSet::DELEGATE_EXACT;
        assert!(set.is_well_formed());
        assert!(set.contains(TransferMode::DelegateExact));
        assert!(!set.contains(TransferMode::Delegate));
        assert_eq!(InvocationTransferModeSet::from_bits(set.bits()), Some(set));
    }

    #[test]
    fn send_cannot_borrow_or_delegate_origin() {
        let mut send = rule(1);
        send.mode = InvokeMode::Send;
        send.call_kind = InvocationCallKind::Delegated;
        assert!(!send.is_well_formed());

        send.call_kind = InvocationCallKind::Own;
        send.attachment_count = 1;
        send.attachments[0] = InvocationAttachmentPolicyProfile::new(
            HandleType::File,
            InvocationTransferModeSet::BORROW,
            1,
            1,
            0,
        );
        assert!(!send.is_well_formed());
    }

    #[test]
    fn canonical_encoding_covers_shape_attachments_and_decision() {
        let baseline = rule(1);
        let encoded = encode_invocation_policy_rule(baseline).unwrap();
        assert_eq!(encoded[11], BulkTerminalDisposition::NoBulk as u8);
        assert_eq!(&encoded[12..16], &[0; 4]);
        let mut changed = baseline;
        changed.maximum_descriptor_words = 2;
        assert_ne!(encode_invocation_policy_rule(changed).unwrap(), encoded);

        changed = baseline;
        changed.decision.maximum_call_ticks += 1;
        assert_ne!(encode_invocation_policy_rule(changed).unwrap(), encoded);

        changed = baseline;
        changed.attachment_count = 1;
        changed.attachments[0] = InvocationAttachmentPolicyProfile::new(
            HandleType::File,
            InvocationTransferModeSet::MOVE,
            3,
            4,
            1,
        );
        assert_ne!(encode_invocation_policy_rule(changed).unwrap(), encoded);

        changed = baseline;
        changed.decision.bulk_terminal_disposition = BulkTerminalDisposition::ReturnOnAnyTerminal;
        changed.attachment_count = 1;
        changed.attachments[0] = InvocationAttachmentPolicyProfile::new(
            HandleType::Buffer,
            InvocationTransferModeSet::BORROW,
            3,
            4,
            1,
        );
        assert_ne!(encode_invocation_policy_rule(changed).unwrap(), encoded);
    }

    #[test]
    fn disposition_shape_is_closed_world() {
        let mut no_bulk_with_buffer = rule(1);
        no_bulk_with_buffer.attachment_count = 1;
        no_bulk_with_buffer.attachments[0] = InvocationAttachmentPolicyProfile::new(
            HandleType::Buffer,
            InvocationTransferModeSet::BORROW,
            3,
            4,
            1,
        );
        assert!(!no_bulk_with_buffer.is_well_formed());

        let mut return_bulk = rule(1);
        return_bulk.decision.bulk_terminal_disposition =
            BulkTerminalDisposition::ReturnOnAnyTerminal;
        return_bulk.attachment_count = 1;
        return_bulk.attachments[0] = InvocationAttachmentPolicyProfile::new(
            HandleType::Buffer,
            InvocationTransferModeSet::BORROW,
            3,
            4,
            1,
        );
        assert!(return_bulk.is_well_formed());

        let mut missing_bulk = return_bulk;
        missing_bulk.attachment_count = 0;
        missing_bulk.attachments = InvocationPolicyRuleProfile::empty_attachments();
        assert!(!missing_bulk.is_well_formed());

        let mut wrong_modes = return_bulk;
        wrong_modes.attachments[0] = InvocationAttachmentPolicyProfile::new(
            HandleType::Buffer,
            InvocationTransferModeSet::BORROW.union(InvocationTransferModeSet::MOVE),
            3,
            4,
            1,
        );
        assert!(!wrong_modes.is_well_formed());

        let mut double_bulk = return_bulk;
        double_bulk.attachment_count = 2;
        double_bulk.attachments[1] = InvocationAttachmentPolicyProfile::new(
            HandleType::Buffer,
            InvocationTransferModeSet::BORROW,
            3,
            4,
            1,
        );
        assert!(!double_bulk.is_well_formed());
    }

    #[test]
    fn namespace_no_bulk_requires_exact_read_control_shape() {
        let mut read = rule(crate::namespace::READ.0);
        read.minimum_inline_words = 2;
        read.minimum_descriptor_words = 1;
        read.attachment_count = 2;
        read.attachments[0] = InvocationAttachmentPolicyProfile::new(
            HandleType::Buffer, InvocationTransferModeSet::BORROW,
            crate::kernel_abi::BUFFER_RIGHT_READ, 0, 0,
        );
        read.attachments[1] = InvocationAttachmentPolicyProfile::new(
            HandleType::Namespace, InvocationTransferModeSet::BORROW, 0, 0, 0,
        );
        assert!(read.is_well_formed());
        let encoded = encode_invocation_policy_rule(read).unwrap();
        assert_eq!(decode_invocation_policy_rule(&encoded), Some(read));
        for fault in 0..20 {
            let mut changed = read;
            match fault {
                0 => changed.operation = OperationId(2),
                1 => changed.mode = InvokeMode::Send,
                2 => changed.call_kind = InvocationCallKind::Delegated,
                3 => changed.minimum_inline_words = 1,
                4 => changed.maximum_inline_words = 3,
                5 => changed.minimum_descriptor_words = 0,
                6 => changed.maximum_descriptor_words = 2,
                7 => changed.attachment_count = 3,
                8 => changed.attachments[1].kind = HandleType::File,
                9 => changed.attachments[0].transfer_modes = InvocationTransferModeSet::MOVE,
                10 => changed.attachments[0].maximum_rights = 0,
                11 => changed.attachments[0].maximum_operation_budget = 1,
                12 => changed.attachments[0].maximum_delegation_depth = 1,
                13 => changed.attachments[1].kind = HandleType::Buffer,
                14 => changed.attachments[1].transfer_modes = InvocationTransferModeSet::MOVE,
                15 => changed.attachments[1].maximum_rights = 1,
                16 => changed.attachments[1].maximum_operation_budget = 1,
                17 => changed.attachments[1].maximum_delegation_depth = 1,
                18 => changed.attachments.swap(0, 1),
                19 => changed.attachments[2] = changed.attachments[1],
                _ => unreachable!(),
            }
            assert!(!changed.is_well_formed(), "fault {fault}");
        }
    }

    #[test]
    fn canonical_rule_decodes_only_exact_profiles() {
        let mut original = rule(9);
        original.mode = InvokeMode::Send;
        original.maximum_inline_words = 2;
        original.maximum_descriptor_words = 1;
        original.attachment_count = 2;
        original.attachments[0] = InvocationAttachmentPolicyProfile::new(
            HandleType::File,
            InvocationTransferModeSet::MOVE.union(InvocationTransferModeSet::DELEGATE_EXACT),
            0x1122,
            0x3344,
            3,
        );
        original.attachments[1] = InvocationAttachmentPolicyProfile::new(
            HandleType::Endpoint,
            InvocationTransferModeSet::DELEGATE,
            0x5566,
            0x7788,
            4,
        );
        original.decision.operation_units = 8;
        original.decision.maximum_call_ticks = 99;
        original.decision.reservation = InvocationBudgetProfile::new(10, 2, 30, 4);
        original.decision.per_origin_outstanding_limit = 6;
        original.decision.per_origin_budget_limit = InvocationBudgetProfile::new(20, 3, 40, 5);
        original.decision.maximum_delegation_depth = 7;
        let encoded = encode_invocation_policy_rule(original).unwrap();
        assert_eq!(decode_invocation_policy_rule(&encoded), Some(original));

        for length in 0..encoded.len() {
            assert_eq!(decode_invocation_policy_rule(&encoded[..length]), None);
        }
        let mut trailing = encoded.to_vec();
        trailing.push(0);
        assert_eq!(decode_invocation_policy_rule(&trailing), None);
        for offset in [12, 15, 16 + 3, 16 + 21, 16 + 24 + 3] {
            let mut changed = encoded;
            changed[offset] = 1;
            assert_eq!(decode_invocation_policy_rule(&changed), None);
        }
        for (offset, value) in [(4, 9), (5, 9), (11, 9), (16, 0xff)] {
            let mut changed = encoded;
            changed[offset] = value;
            assert_eq!(decode_invocation_policy_rule(&changed), None);
        }

        let mut all_slots = rule(10);
        all_slots.attachment_count = MAX_HANDLE_ATTACHMENTS;
        for (index, attachment) in all_slots.attachments.iter_mut().enumerate() {
            *attachment = InvocationAttachmentPolicyProfile::new(
                if index % 2 == 0 {
                    HandleType::File
                } else {
                    HandleType::Endpoint
                },
                InvocationTransferModeSet::MOVE,
                index as u64 + 1,
                index as u64 + 11,
                index as u8,
            );
        }
        let all_slots_bytes = encode_invocation_policy_rule(all_slots).unwrap();
        assert_eq!(
            decode_invocation_policy_rule(&all_slots_bytes),
            Some(all_slots)
        );

        let mut tail = encoded;
        tail[303] = 1;
        assert_eq!(decode_invocation_policy_rule(&tail), None);
    }
}
