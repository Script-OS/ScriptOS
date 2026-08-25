use std::env;
use std::path::PathBuf;

use packaging::raw_image::{build_raw_image, RawImageBuildSpec};

struct Arguments {
    bundle: PathBuf,
    signing_key: PathBuf,
    output: PathBuf,
    image_bytes: u64,
}

fn main() {
    let arguments = parse_arguments().unwrap_or_else(|error| {
        eprintln!("build-c3-raw-image: {error}");
        eprintln!(
            "usage: build-c3-raw-image --bundle PATH --signing-key PKCS8.der \
             --output PATH --image-bytes BYTES"
        );
        std::process::exit(2);
    });
    let manifest = packaging::qemu_virt_m1_c3::manifest();
    if let Err(error) = build_raw_image(RawImageBuildSpec {
        manifest,
        bundle_path: &arguments.bundle,
        signing_key_path: &arguments.signing_key,
        output_path: &arguments.output,
        image_bytes: arguments.image_bytes,
    }) {
        eprintln!("build-c3-raw-image: {error}");
        std::process::exit(1);
    }
}

fn parse_arguments() -> Result<Arguments, &'static str> {
    let mut bundle = None;
    let mut signing_key = None;
    let mut output = None;
    let mut image_bytes = None;
    let mut arguments = env::args_os().skip(1);
    while let Some(flag) = arguments.next() {
        let value = arguments.next().ok_or("every flag requires one value")?;
        match flag.to_str() {
            Some("--bundle") if bundle.is_none() => bundle = Some(PathBuf::from(value)),
            Some("--signing-key") if signing_key.is_none() => {
                signing_key = Some(PathBuf::from(value));
            }
            Some("--output") if output.is_none() => output = Some(PathBuf::from(value)),
            Some("--image-bytes") if image_bytes.is_none() => {
                image_bytes = value.to_str().and_then(|value| value.parse::<u64>().ok());
                if image_bytes.is_none() {
                    return Err("--image-bytes must be a decimal u64");
                }
            }
            _ => return Err("unknown or duplicate argument"),
        }
    }
    Ok(Arguments {
        bundle: bundle.ok_or("missing --bundle")?,
        signing_key: signing_key.ok_or("missing --signing-key")?,
        output: output.ok_or("missing --output")?,
        image_bytes: image_bytes.ok_or("missing --image-bytes")?,
    })
}
