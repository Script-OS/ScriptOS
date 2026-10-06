#![no_std]
#![no_main]

#[allow(dead_code)]
#[path = "../../../../machines/qemu-virt-m1-c3.rs"]
mod machine_generation;

#[path = "../formal_entry.rs"]
mod formal_entry;

fn kernel_input() -> sos_kernel::formal_bootstrap::FormalKernelBootInput<'static> {
    let manifest = machine_generation::manifest();
    sos_kernel::formal_bootstrap::FormalKernelBootInput::SingleKernel {
        trust_policy_epoch: manifest.machine_policy_epoch(),
        roots: manifest
            .boot_service_set_policy()
            .expect("C3 manifest has a root profile"),
        machine_policy_digest: manifest.policy_digest(),
        placement: manifest
            .kernel_bootstrap_profile()
            .expect("C3 manifest is single-kernel"),
    }
}
