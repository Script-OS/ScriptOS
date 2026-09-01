use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use packaging::kernel_elf::{build_kernel_elf_artifact, KernelElfBuildError, KernelElfBuildPolicy};

fn main() {
    if let Err(error) = run() {
        eprintln!("build-kernel-artifact: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let arguments = parse_arguments(env::args_os().skip(1))?;
    if arguments.plan == arguments.image {
        return Err("plan and image outputs must be distinct".into());
    }
    let elf = fs::read(&arguments.elf)
        .map_err(|error| format!("cannot read {}: {error}", arguments.elf.display()))?;
    let artifact = build_kernel_elf_artifact(
        &elf,
        KernelElfBuildPolicy {
            kernel_image_bytes_object: arguments.kernel_image_object,
            stack_bytes: arguments.stack_bytes,
            page_table_bytes: arguments.page_table_bytes,
        },
    )
    .map_err(format_build_error)?;

    write_new(&arguments.plan, artifact.plan())?;
    if let Err(error) = write_new(&arguments.image, artifact.image()) {
        let _ = fs::remove_file(&arguments.plan);
        return Err(error);
    }
    println!(
        "kernel artifact ready: plan={} bytes image={} bytes",
        artifact.plan().len(),
        artifact.image().len()
    );
    Ok(())
}

struct Arguments {
    elf: PathBuf,
    plan: PathBuf,
    image: PathBuf,
    kernel_image_object: u32,
    stack_bytes: u64,
    page_table_bytes: u64,
}

fn parse_arguments(
    mut arguments: impl Iterator<Item = std::ffi::OsString>,
) -> Result<Arguments, String> {
    let mut elf = None;
    let mut plan = None;
    let mut image = None;
    let mut kernel_image_object = None;
    let mut stack_bytes = None;
    let mut page_table_bytes = None;
    while let Some(flag) = arguments.next() {
        let value = arguments
            .next()
            .ok_or_else(|| format!("missing value for {}", flag.to_string_lossy()))?;
        match flag.to_str() {
            Some("--elf") => elf = Some(PathBuf::from(value)),
            Some("--plan") => plan = Some(PathBuf::from(value)),
            Some("--image") => image = Some(PathBuf::from(value)),
            Some("--kernel-image-object") => {
                kernel_image_object = Some(parse_u32(&value, "kernel image object")?)
            }
            Some("--stack-bytes") => stack_bytes = Some(parse_u64(&value, "stack bytes")?),
            Some("--page-table-bytes") => {
                page_table_bytes = Some(parse_u64(&value, "page-table bytes")?)
            }
            _ => return Err(format!("unknown argument {}", flag.to_string_lossy())),
        }
    }
    Ok(Arguments {
        elf: elf.ok_or("missing --elf")?,
        plan: plan.ok_or("missing --plan")?,
        image: image.ok_or("missing --image")?,
        kernel_image_object: kernel_image_object.ok_or("missing --kernel-image-object")?,
        stack_bytes: stack_bytes.ok_or("missing --stack-bytes")?,
        page_table_bytes: page_table_bytes.ok_or("missing --page-table-bytes")?,
    })
}

fn parse_u32(value: &std::ffi::OsStr, name: &str) -> Result<u32, String> {
    value
        .to_str()
        .ok_or_else(|| format!("{name} is not UTF-8"))?
        .parse()
        .map_err(|_| format!("invalid {name}"))
}

fn parse_u64(value: &std::ffi::OsStr, name: &str) -> Result<u64, String> {
    value
        .to_str()
        .ok_or_else(|| format!("{name} is not UTF-8"))?
        .parse()
        .map_err(|_| format!("invalid {name}"))
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("cannot create {}: {error}", path.display()))?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(format!("cannot write {}: {error}", path.display()));
    }
    Ok(())
}

fn format_build_error(error: KernelElfBuildError) -> String {
    format!("ELF rejected: {error:?}")
}
