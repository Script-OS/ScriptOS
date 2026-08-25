use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use packaging::root_elf::{build_root_elf_artifact, RootElfBuildError, RootElfBuildPolicy};
use shared::startup_abi::EntryContractId;

fn main() {
    if let Err(error) = run() {
        eprintln!("build-root-artifact: {error}");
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
    let artifact = build_root_elf_artifact(
        &elf,
        RootElfBuildPolicy {
            root_image_bytes_object: arguments.root_image_object,
            stack_bytes: arguments.stack_bytes,
            package_revision_digest: arguments.package_revision_digest,
            entry_contract: arguments.entry_contract,
        },
    )
    .map_err(format_build_error)?;

    write_new(&arguments.plan, &artifact.plan)?;
    if let Err(error) = write_new(&arguments.image, &artifact.image) {
        let _ = fs::remove_file(&arguments.plan);
        return Err(error);
    }
    println!(
        "root artifact ready: plan={} bytes image={} bytes",
        artifact.plan.len(),
        artifact.image.len()
    );
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct Arguments {
    elf: PathBuf,
    plan: PathBuf,
    image: PathBuf,
    root_image_object: u32,
    stack_bytes: u64,
    package_revision_digest: [u8; 32],
    entry_contract: EntryContractId,
}

fn parse_arguments(mut arguments: impl Iterator<Item = OsString>) -> Result<Arguments, String> {
    let mut elf = None;
    let mut plan = None;
    let mut image = None;
    let mut root_image_object = None;
    let mut stack_bytes = None;
    let mut package_revision_digest = None;
    let mut entry_contract = None;
    while let Some(flag) = arguments.next() {
        let value = arguments
            .next()
            .ok_or_else(|| format!("missing value for {}", flag.to_string_lossy()))?;
        match flag.to_str() {
            Some("--elf") => set_once(&mut elf, PathBuf::from(value), "--elf")?,
            Some("--plan") => set_once(&mut plan, PathBuf::from(value), "--plan")?,
            Some("--image") => set_once(&mut image, PathBuf::from(value), "--image")?,
            Some("--root-image-object") => set_once(
                &mut root_image_object,
                parse_u32(&value, "root image object")?,
                "--root-image-object",
            )?,
            Some("--stack-bytes") => set_once(
                &mut stack_bytes,
                parse_u64(&value, "stack bytes")?,
                "--stack-bytes",
            )?,
            Some("--package-revision-digest") => set_once(
                &mut package_revision_digest,
                parse_digest(&value)?,
                "--package-revision-digest",
            )?,
            Some("--entry-contract-id") => set_once(
                &mut entry_contract,
                parse_entry_contract(&value)?,
                "--entry-contract-id",
            )?,
            _ => return Err(format!("unknown argument {}", flag.to_string_lossy())),
        }
    }
    Ok(Arguments {
        elf: elf.ok_or("missing --elf")?,
        plan: plan.ok_or("missing --plan")?,
        image: image.ok_or("missing --image")?,
        root_image_object: root_image_object.ok_or("missing --root-image-object")?,
        stack_bytes: stack_bytes.ok_or("missing --stack-bytes")?,
        package_revision_digest: package_revision_digest
            .ok_or("missing --package-revision-digest")?,
        entry_contract: entry_contract.ok_or("missing --entry-contract-id")?,
    })
}

fn set_once<T>(slot: &mut Option<T>, value: T, flag: &str) -> Result<(), String> {
    if slot.replace(value).is_some() {
        return Err(format!("duplicate {flag}"));
    }
    Ok(())
}

fn parse_u32(value: &OsStr, name: &str) -> Result<u32, String> {
    value
        .to_str()
        .ok_or_else(|| format!("{name} is not UTF-8"))?
        .parse()
        .map_err(|_| format!("invalid {name}"))
}

fn parse_u64(value: &OsStr, name: &str) -> Result<u64, String> {
    value
        .to_str()
        .ok_or_else(|| format!("{name} is not UTF-8"))?
        .parse()
        .map_err(|_| format!("invalid {name}"))
}

fn parse_digest(value: &OsStr) -> Result<[u8; 32], String> {
    let text = value
        .to_str()
        .ok_or("package revision digest is not UTF-8")?;
    if text.len() != 64 {
        return Err("package revision digest must be exactly 64 hexadecimal characters".into());
    }
    let mut digest = [0u8; 32];
    for (index, pair) in text.as_bytes().chunks_exact(2).enumerate() {
        digest[index] = (hex_nibble(pair[0], "package revision digest")? << 4)
            | hex_nibble(pair[1], "package revision digest")?;
    }
    if digest == [0; 32] {
        return Err("package revision digest must be nonzero".into());
    }
    Ok(digest)
}

fn parse_entry_contract(value: &OsStr) -> Result<EntryContractId, String> {
    let text = value.to_str().ok_or("entry contract id is not UTF-8")?;
    if text.len() != 32 {
        return Err("entry contract id must be exactly 32 hexadecimal characters".into());
    }
    let mut bytes = [0u8; 16];
    for (index, pair) in text.as_bytes().chunks_exact(2).enumerate() {
        bytes[index] = (hex_nibble(pair[0], "entry contract id")? << 4)
            | hex_nibble(pair[1], "entry contract id")?;
    }
    EntryContractId::new(bytes).ok_or("entry contract id must be nonzero".into())
}

fn hex_nibble(byte: u8, name: &str) -> Result<u8, String> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(format!("{name} must be hexadecimal")),
    }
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

fn format_build_error(error: RootElfBuildError) -> String {
    format!("ELF rejected: {error:?}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_arguments() -> Vec<OsString> {
        [
            "--elf",
            "root.elf",
            "--plan",
            "root.plan",
            "--image",
            "root.image",
            "--root-image-object",
            "7",
            "--stack-bytes",
            "65536",
            "--package-revision-digest",
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "--entry-contract-id",
            "00112233445566778899aabbccddeeff",
        ]
        .into_iter()
        .map(OsString::from)
        .collect()
    }

    #[test]
    fn parses_exact_closed_world_inputs() {
        let arguments = parse_arguments(valid_arguments().into_iter()).unwrap();
        assert_eq!(arguments.root_image_object, 7);
        assert_eq!(arguments.stack_bytes, 65536);
        assert_eq!(
            arguments.package_revision_digest[0..4],
            [0x01, 0x23, 0x45, 0x67]
        );
        assert_eq!(
            arguments.entry_contract.bytes(),
            [
                0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
                0xee, 0xff,
            ]
        );
    }

    #[test]
    fn rejects_duplicate_and_noncanonical_digest_inputs() {
        let mut duplicate = valid_arguments();
        duplicate.extend([OsString::from("--stack-bytes"), OsString::from("4096")]);
        assert_eq!(
            parse_arguments(duplicate.into_iter()).unwrap_err(),
            "duplicate --stack-bytes"
        );

        for digest in [
            "00",
            "gg23456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "0000000000000000000000000000000000000000000000000000000000000000",
        ] {
            assert!(parse_digest(OsStr::new(digest)).is_err());
        }

        assert_eq!(
            parse_entry_contract(OsStr::new("00112233445566778899aabbccddeefg")).unwrap_err(),
            "entry contract id must be hexadecimal"
        );
        assert_eq!(
            parse_entry_contract(OsStr::new("00000000000000000000000000000000")).unwrap_err(),
            "entry contract id must be nonzero"
        );
    }
}
