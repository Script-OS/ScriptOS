#![no_std]
#![no_main]

mod local_input {
    include!(env!("SCRIPTOS_M1_LOCAL_KERNEL_PROFILE_RS"));
}

#[path = "../formal_entry.rs"]
mod formal_entry;

fn kernel_input() -> sos_kernel::formal_bootstrap::FormalKernelBootInput<'static> {
    sos_kernel::formal_bootstrap::FormalKernelBootInput::M1Local {
        trust_policy_epoch: local_input::MACHINE_POLICY_EPOCH,
        system: local_input::M1_SYSTEM,
        roots: local_input::m1_local_roots(),
        placement: local_input::KERNEL_BOOTSTRAP_PROFILE,
        stack_bytes: local_input::KERNEL_STACK_BYTES,
        page_table_bytes: local_input::KERNEL_PAGE_TABLE_BYTES,
    }
}
