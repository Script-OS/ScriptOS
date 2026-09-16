mod build_c3_common;

use std::env;
use std::ffi::OsString;
use std::io::{self, Write};

use build_c3_common::{
    build_machine_root_artifacts, collect_arguments, reject_unknown, MachineRootArguments,
    MACHINE_ROOT_USAGE,
};
use packaging::c3_profile::emit_boot_service_set_profile_source;

fn main() {
    let arguments = match parse_arguments(env::args_os().skip(1)) {
        Ok(arguments) => arguments,
        Err(error) => {
            eprintln!("build-c3-profile-source: {error}");
            eprintln!("{}", usage());
            std::process::exit(2);
        }
    };
    if let Err(error) = run(arguments) {
        eprintln!("build-c3-profile-source: {error}");
        std::process::exit(1);
    }
}

fn run(arguments: MachineRootArguments) -> Result<(), String> {
    let roots = build_machine_root_artifacts(&arguments)?;
    let profiles = packaging::c4_profile::c4_root_profiles(
        &roots.pm,
        &roots.mm,
        &roots.audit,
        &roots.block,
        &roots.rng,
        &roots.raw_store,
        &roots.entropy,
        &roots.package,
        &roots.identity,
        &roots.credential,
        &roots.assembler,
        packaging::qemu_virt_m1_c3::bootstrap_catalog_binding(),
    )
    .map_err(|error| format!("eleven-root projection rejected: {error:?}"))?;
    let profile = packaging::c4_profile::c4_boot_service_set_policy(
        &profiles,
        &packaging::qemu_virt_m1_c3::SYSTEM_MEMORY_POLICY,
    )
    .map_err(|error| format!("machine memory projection rejected: {error:?}"))?;
    let source = emit_boot_service_set_profile_source(profile)
        .map_err(|error| format!("machine profile source rejected: {error:?}"))?;
    io::stdout()
        .write_all(source.as_bytes())
        .and_then(|()| io::stdout().flush())
        .map_err(|error| format!("cannot write generated source to stdout: {error}"))
}

fn parse_arguments(
    arguments: impl Iterator<Item = OsString>,
) -> Result<MachineRootArguments, String> {
    let mut arguments = collect_arguments(arguments)?;
    let roots = MachineRootArguments::take_from(&mut arguments)?;
    reject_unknown(&arguments)?;
    Ok(roots)
}

fn usage() -> String {
    format!("usage: build-c3-profile-source {MACHINE_ROOT_USAGE}")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn valid_arguments() -> Vec<OsString> {
        build_c3_common::valid_test_arguments()
    }

    fn replace_value(arguments: &mut [OsString], flag: &str, replacement: &str) {
        let index = arguments
            .iter()
            .position(|value| value == flag)
            .expect("fixture flag exists");
        arguments[index + 1] = OsString::from(replacement);
    }

    #[test]
    fn parses_eleven_root_closed_world_inputs() {
        let arguments = parse_arguments(valid_arguments().into_iter()).unwrap();
        assert_eq!(arguments.pm_elf, PathBuf::from("pm.elf"));
        assert_eq!(arguments.audit_elf, PathBuf::from("audit.elf"));
        assert_eq!(arguments.raw_store_elf, PathBuf::from("raw-store.elf"));
        assert_eq!(arguments.stack_bytes, 65536);
        assert_eq!(arguments.system_workspace_id, 9);
        assert_eq!(arguments.workspace_generation, 7);
        assert_eq!(arguments.identity_policy_revision, 2);
        assert_eq!(arguments.charge_policy_revision, 3);
    }

    #[test]
    fn rejects_duplicate_unknown_and_noncanonical_inputs() {
        let mut duplicate = valid_arguments();
        duplicate.extend([OsString::from("--pm-elf"), OsString::from("pm2.elf")]);
        assert_eq!(
            parse_arguments(duplicate.into_iter()).unwrap_err(),
            "duplicate --pm-elf"
        );

        let mut unknown = valid_arguments();
        unknown.extend([OsString::from("--bundle"), OsString::from("bundle.bin")]);
        assert_eq!(
            parse_arguments(unknown.into_iter()).unwrap_err(),
            "unknown argument --bundle"
        );

        let mut invalid_digest = valid_arguments();
        replace_value(
            &mut invalid_digest,
            "--source-revision-digest",
            "0000000000000000000000000000000000000000000000000000000000000000",
        );
        assert_eq!(
            parse_arguments(invalid_digest.into_iter()).unwrap_err(),
            "source revision digest must be nonzero"
        );

        let mut empty_codegen = valid_arguments();
        replace_value(&mut empty_codegen, "--ordinary-codegen-contract", "");
        assert_eq!(
            parse_arguments(empty_codegen.into_iter()).unwrap_err(),
            "ordinary codegen contract must be nonempty"
        );
    }

    #[test]
    fn rejects_missing_required_inputs_and_zero_identity() {
        let mut missing = valid_arguments();
        missing.retain(|value| value != "--entropy-linker-script" && value != "entropy.ld");
        assert_eq!(
            parse_arguments(missing.into_iter()).unwrap_err(),
            "missing --entropy-linker-script"
        );

        let mut zero_generation = valid_arguments();
        replace_value(&mut zero_generation, "--workspace-generation", "0");
        assert_eq!(
            parse_arguments(zero_generation.into_iter()).unwrap_err(),
            "workspace generation must be nonzero"
        );

        let mut zero_workspace = valid_arguments();
        replace_value(&mut zero_workspace, "--system-workspace-id", "0");
        assert_eq!(
            parse_arguments(zero_workspace.into_iter()).unwrap_err(),
            "system workspace id must be nonzero"
        );
    }
}
