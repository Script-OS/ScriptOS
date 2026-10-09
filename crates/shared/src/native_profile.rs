//! Versioned ordinary Native support declarations, without admission authority.
//! See native-semantic-profile-v1.0.md. IDs name fixed contracts, not build tools.

pub use crate::system_boot::SCRIPTOS_NATIVE_RV64_SEMANTIC_PROFILE_ID as RV64_TARGET;
pub const NATIVE_ABI: [u8; 16] = *b"SOS.RV64.ABI.v2\0";
pub const EAGER_PIC_NO_TLS: [u8; 32] = *b"SOS.Native.EagerPic.NoTls.v1\0\0\0\0";
pub const CLOSURE_CACHE: [u8; 32] = *b"SOS.Native.ClosureCache.v1\0\0\0\0\0\0";

/// Platform ABI requirements only. Each content/interface contract still supplies
/// its complete function/data/ownership/error/concurrency semantics separately.
pub const ABI_REQUIREMENT: &[u8] = b"ScriptOS Native ABI Requirement v4\n\
native-abi=SOS.RV64.ABI.v2\n\
calling-convention=RISC-V LP64 integer; stack-alignment=16\n\
data-layout=little-endian; int=32; long=64; pointer=64\n\
kernel-abi=14; trap-class=1; startup-abi=2\n\
entry=sealed StartupData in a0/a1/a2; PC-relative gp; no CRT stack arguments\n\
cross-package=versioned C-compatible content contracts; no Rust ABI or unwinding\n\
services=exact InterfaceId/revision/full-contract requirements; no ambient authority\n";

#[cfg(feature = "package-format")]
pub fn abi_requirement_digest() -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(b"ScriptOS Native ABI Requirement v4\0");
    hash.update(&(ABI_REQUIREMENT.len() as u64).to_le_bytes());
    hash.update(ABI_REQUIREMENT);
    *hash.finalize().as_bytes()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Target,
    Features,
    NativeAbi,
    Loader,
    AbiRequirement,
    DerivedPolicy,
    Declaration,
}

/// Recognize supported declarations. This does not parse ELF, prove machine-code
/// behavior, choose providers or establish current machine/workspace policy.
#[cfg(feature = "package-format")]
pub fn check(note: &crate::native_notes::AbiNote) -> Result<(), Error> {
    note.encode(&mut [0; crate::native_notes::ABI_BYTES])
        .map_err(|_| Error::Declaration)?;
    if note.target_profile != RV64_TARGET {
        return Err(Error::Target);
    }
    // RV64IMAC + Zicsr/Zifencei is the existing target baseline. No extra bit has
    // been assigned; nonzero requirements must not be silently ignored.
    if note.required_features != 0 {
        return Err(Error::Features);
    }
    if note.native_abi != NATIVE_ABI {
        return Err(Error::NativeAbi);
    }
    if note.loader_profile != EAGER_PIC_NO_TLS {
        return Err(Error::Loader);
    }
    if note.abi_requirement != abi_requirement_digest() {
        return Err(Error::AbiRequirement);
    }
    if note.derived_policy != CLOSURE_CACHE {
        return Err(Error::DerivedPolicy);
    }
    Ok(())
}

#[cfg(all(test, feature = "package-format"))]
mod tests {
    extern crate std;

    use super::*;
    use crate::native_notes::AbiNote;
    #[test]
    fn support_is_exact_and_does_not_select_application_entry_contracts() {
        let kernel_requirement = std::format!(
            "kernel-abi={}; trap-class=1; startup-abi={}",
            crate::kernel_abi::KERNEL_ABI_REVISION,
            crate::startup_abi::STARTUP_ABI_REVISION
        );
        assert!(ABI_REQUIREMENT
            .split(|byte| *byte == b'\n')
            .any(|line| line == kernel_requirement.as_bytes()));
        let note = AbiNote {
            roles: 1,
            link_model: 1,
            target_profile: RV64_TARGET,
            required_features: 0,
            native_abi: NATIVE_ABI,
            kernel_abi: crate::kernel_abi::KERNEL_ABI_REVISION,
            trap_abi: 1,
            startup_abi: crate::startup_abi::STARTUP_ABI_REVISION,
            entry_contract: [7; 16],
            loader_profile: EAGER_PIC_NO_TLS,
            abi_requirement: abi_requirement_digest(),
            derived_policy: CLOSURE_CACHE,
            imports_digest: [1; 32],
            service_requirements_digest: [2; 32],
        };
        assert_eq!(check(&note), Ok(()));
        let mut old = note;
        // Canonical Requirement v3/kernel-abi=10 digest from the previous corpus.
        // A current outer ABI declaration cannot turn that old requirement into support.
        old.abi_requirement = [
            248, 248, 208, 199, 207, 144, 159, 110, 74, 102, 210, 225, 15, 242, 250, 253, 103, 18,
            129, 121, 234, 245, 168, 181, 163, 213, 137, 62, 215, 165, 83, 132,
        ];
        assert_eq!(check(&old), Err(Error::AbiRequirement));
        old = note;
        old.startup_abi = 1;
        assert_eq!(check(&old), Err(Error::Declaration));
        old = note;
        old.native_abi = *b"SOS.RV64.ABI.v1\0";
        assert_eq!(check(&old), Err(Error::NativeAbi));
        let mut another = note;
        another.entry_contract = [8; 16];
        assert_eq!(check(&another), Ok(()));
        another.roles = 3;
        assert_eq!(check(&another), Ok(()));
        another.roles = 2;
        another.entry_contract = [0; 16];
        assert_eq!(check(&another), Ok(()));
        for (field, error) in [
            Error::Target,
            Error::Features,
            Error::NativeAbi,
            Error::Loader,
            Error::AbiRequirement,
            Error::DerivedPolicy,
            Error::Declaration,
        ]
        .into_iter()
        .enumerate()
        {
            let mut bad = note;
            match field {
                0 => bad.target_profile[0] ^= 1,
                1 => bad.required_features = 1 << 63,
                2 => bad.native_abi[0] ^= 1,
                3 => bad.loader_profile[0] ^= 1,
                4 => bad.abi_requirement[0] ^= 1,
                5 => bad.derived_policy[0] ^= 1,
                _ => bad.kernel_abi -= 1,
            }
            assert_eq!(check(&bad), Err(error));
        }
    }
}
