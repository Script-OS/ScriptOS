mod build_c3_common;

use std::env;
use std::ffi::OsString;
use std::path::PathBuf;

use build_c3_common::{
    build_machine_root_artifacts, collect_arguments, read_file, reject_unknown, take_nonzero_u64,
    take_path, take_u64, MachineRootArguments, MACHINE_ROOT_USAGE,
};
use packaging::c3_generation::assemble_c4_boot_bundle;
use packaging::kernel_elf::{build_kernel_elf_artifact, KernelElfBuildPolicy};
use packaging::raw_image::write_machine_raw_image;
use shared::system_boot::C4_KERNEL_IMAGE_OBJECT_INDEX;

#[derive(Debug)]
struct Arguments {
    roots: MachineRootArguments,
    kernel_elf: PathBuf,
    kernel_stack_bytes: u64,
    kernel_page_table_bytes: u64,
    generation_sequence: u64,
    boot_signing_key: PathBuf,
    output: PathBuf,
    image_bytes: u64,
}

fn main() {
    let arguments = match parse_arguments(env::args_os().skip(1)) {
        Ok(arguments) => arguments,
        Err(error) => {
            eprintln!("build-c3-raw-image: {error}");
            eprintln!("{}", usage());
            std::process::exit(2);
        }
    };
    if let Err(error) = run(arguments) {
        eprintln!("build-c3-raw-image: {error}");
        std::process::exit(1);
    }
}

fn run(arguments: Arguments) -> Result<(), String> {
    let roots = build_machine_root_artifacts(&arguments.roots)?;
    let kernel_elf = read_file(&arguments.kernel_elf, "formal kernel ELF")?;
    let kernel = build_kernel_elf_artifact(
        &kernel_elf,
        KernelElfBuildPolicy {
            kernel_image_bytes_object: C4_KERNEL_IMAGE_OBJECT_INDEX,
            stack_bytes: arguments.kernel_stack_bytes,
            page_table_bytes: arguments.kernel_page_table_bytes,
        },
    )
    .map_err(|error| format!("formal kernel artifact rejected: {error:?}"))?;
    let manifest = packaging::qemu_virt_m1_c3::manifest();
    let assembly = assemble_c4_boot_bundle(
        manifest,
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
        manifest.bootstrap_catalog_binding(),
        &kernel,
        arguments.generation_sequence,
    )
    .map_err(|error| format!("eleven-root machine bundle rejected: {error:?}"))?;
    write_machine_raw_image(
        &assembly,
        &arguments.boot_signing_key,
        &arguments.output,
        arguments.image_bytes,
        include_bytes!("../../../../machines/qemu-virt-m1-catalog.bin"),
        &bootstrap_packages(),
    )
    .map_err(|error| error.to_string())
}

// Exact ordinary test input selected by the checked QEMU machine catalog. These are complete
// signed Native packages; the original provisioner rechecks their content and current policy.
// They are host authoring inputs, never embedded in a SYSTEM executable or a fallback source.
fn bootstrap_packages() -> [packaging::bootstrap_provision::Package<'static>; 2] {
    macro_rules! content {
        ($name:literal) => {
            include_bytes!(concat!("../../tests/fixtures/native-content/", $name)).as_slice()
        };
    }
    macro_rules! proof {
        ($name:literal) => {
            include_bytes!(concat!("../../tests/fixtures/native-provenance/", $name)).as_slice()
        };
    }
    const PACKAGES: [packaging::bootstrap_provision::Package<'static>; 2] = [
        packaging::bootstrap_provision::Package {
            manifest: content!("consumer.manifest"),
            objects: &[
                content!("answer.contract"),
                content!("consumer.elf"),
                content!("consumer.entry-contract"),
            ],
            attestations: &[proof!("consumer.provenance")],
        },
        packaging::bootstrap_provision::Package {
            manifest: content!("provider1.manifest"),
            objects: &[content!("answer.contract"), content!("provider1.elf")],
            attestations: &[proof!("provider1.provenance")],
        },
    ];
    PACKAGES
}

fn parse_arguments(arguments: impl Iterator<Item = OsString>) -> Result<Arguments, String> {
    let mut arguments = collect_arguments(arguments)?;
    let roots = MachineRootArguments::take_from(&mut arguments)?;
    let kernel_elf = take_path(&mut arguments, "--kernel-elf")?;
    let kernel_stack_bytes =
        take_u64(&mut arguments, "--kernel-stack-bytes", "kernel stack bytes")?;
    let kernel_page_table_bytes = take_u64(
        &mut arguments,
        "--kernel-page-table-bytes",
        "kernel page-table bytes",
    )?;
    let generation_sequence = take_nonzero_u64(
        &mut arguments,
        "--generation-sequence",
        "generation sequence",
    )?;
    let boot_signing_key = take_path(&mut arguments, "--boot-signing-key")?;
    let output = take_path(&mut arguments, "--output")?;
    let image_bytes = take_u64(&mut arguments, "--image-bytes", "image bytes")?;
    reject_unknown(&arguments)?;
    Ok(Arguments {
        roots,
        kernel_elf,
        kernel_stack_bytes,
        kernel_page_table_bytes,
        generation_sequence,
        boot_signing_key,
        output,
        image_bytes,
    })
}

fn usage() -> String {
    format!(
        "usage: build-c3-raw-image {MACHINE_ROOT_USAGE} \
--kernel-elf PATH --kernel-stack-bytes BYTES --kernel-page-table-bytes BYTES \
--generation-sequence N --boot-signing-key PKCS8.der --output PATH --image-bytes BYTES"
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static TEST_DIRECTORY_SEQUENCE: AtomicU64 = AtomicU64::new(1);

    fn valid_arguments() -> Vec<OsString> {
        let mut arguments = build_c3_common::valid_test_arguments();
        arguments.extend(
            [
                "--kernel-elf",
                "formal-sos.elf",
                "--kernel-stack-bytes",
                "65536",
                "--kernel-page-table-bytes",
                "262144",
                "--generation-sequence",
                "9",
                "--boot-signing-key",
                "boot-key.der",
                "--output",
                "scriptos.raw",
                "--image-bytes",
                "100663296",
            ]
            .into_iter()
            .map(OsString::from),
        );
        arguments
    }

    #[test]
    fn parses_only_complete_eleven_root_raw_inputs() {
        let arguments = parse_arguments(valid_arguments().into_iter()).unwrap();
        assert_eq!(arguments.roots.pm_elf, PathBuf::from("pm.elf"));
        assert_eq!(arguments.kernel_elf, PathBuf::from("formal-sos.elf"));
        assert_eq!(arguments.kernel_stack_bytes, 65536);
        assert_eq!(arguments.kernel_page_table_bytes, 262144);
        assert_eq!(arguments.generation_sequence, 9);
        assert_eq!(arguments.boot_signing_key, PathBuf::from("boot-key.der"));
        assert_eq!(arguments.output, PathBuf::from("scriptos.raw"));
        assert_eq!(arguments.image_bytes, 100_663_296);
    }

    #[test]
    fn rejects_external_bundle_and_old_signing_key_inputs() {
        for (flag, value) in [
            ("--bundle", "generation.bundle"),
            ("--signing-key", "boot-key.der"),
            ("--manifest", "machine.toml"),
            ("--profile", "roots.rs"),
            ("--kernel-image-object", "25"),
            ("--kernel-plan", "kernel.plan"),
        ] {
            let mut arguments = valid_arguments();
            arguments.extend([OsString::from(flag), OsString::from(value)]);
            assert_eq!(
                parse_arguments(arguments.into_iter()).unwrap_err(),
                format!("unknown argument {flag}")
            );
        }
    }

    #[test]
    fn rejects_missing_duplicate_and_zero_generation() {
        let mut duplicate = valid_arguments();
        duplicate.extend([
            OsString::from("--boot-signing-key"),
            OsString::from("other.der"),
        ]);
        assert_eq!(
            parse_arguments(duplicate.into_iter()).unwrap_err(),
            "duplicate --boot-signing-key"
        );

        let mut missing = valid_arguments();
        missing.retain(|value| value != "--kernel-elf" && value != "formal-sos.elf");
        assert_eq!(
            parse_arguments(missing.into_iter()).unwrap_err(),
            "missing --kernel-elf"
        );

        let mut zero_generation = valid_arguments();
        let index = zero_generation
            .iter()
            .position(|value| value == "--generation-sequence")
            .unwrap();
        zero_generation[index + 1] = OsString::from("0");
        assert_eq!(
            parse_arguments(zero_generation.into_iter()).unwrap_err(),
            "generation sequence must be nonzero"
        );
    }

    #[test]
    fn artifact_failure_precedes_boot_key_and_output_creation() {
        let directory = TestDirectory::new();
        let mut arguments = valid_arguments();
        let pm_index = arguments
            .iter()
            .position(|value| value == "--pm-elf")
            .unwrap();
        arguments[pm_index + 1] = directory.path.join("missing-pm.elf").into_os_string();
        let output_index = arguments
            .iter()
            .position(|value| value == "--output")
            .unwrap();
        let output = directory.path.join("scriptos.raw");
        arguments[output_index + 1] = output.as_os_str().to_owned();
        let arguments = parse_arguments(arguments.into_iter()).unwrap();

        let error = run(arguments).unwrap_err();
        assert!(error.contains("cannot read PM ELF"));
        assert!(!output.exists());
    }

    struct TestDirectory {
        path: PathBuf,
    }

    impl TestDirectory {
        fn new() -> Self {
            let sequence = TEST_DIRECTORY_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "scriptos-c3-raw-cli-test-{}-{sequence}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}
