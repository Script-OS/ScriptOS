use std::env;
use std::path::PathBuf;

use packaging::raw_store_image::{build_raw_store_image, RawStoreImageBuildSpec};

struct Arguments {
    output: PathBuf,
    capacity_blocks: u64,
    logical_block_bytes: u32,
    store_id: [u8; 32],
}

fn main() {
    let arguments = parse_arguments().unwrap_or_else(|error| {
        eprintln!("provision-raw-store: {error}");
        eprintln!(
            "usage: provision-raw-store --output PATH --capacity-blocks BLOCKS \
             --logical-block-bytes 512|1024|2048|4096 --store-id 64_HEX_DIGITS"
        );
        std::process::exit(2);
    });
    if let Err(error) = build_raw_store_image(RawStoreImageBuildSpec {
        output_path: &arguments.output,
        capacity_blocks: arguments.capacity_blocks,
        logical_block_bytes: arguments.logical_block_bytes,
        store_id: arguments.store_id,
    }) {
        eprintln!("provision-raw-store: {error}");
        std::process::exit(1);
    }
}

fn parse_arguments() -> Result<Arguments, &'static str> {
    let mut output = None;
    let mut capacity_blocks = None;
    let mut logical_block_bytes = None;
    let mut store_id = None;
    let mut arguments = env::args_os().skip(1);
    while let Some(flag) = arguments.next() {
        let value = arguments.next().ok_or("every flag requires one value")?;
        match flag.to_str() {
            Some("--output") if output.is_none() => output = Some(PathBuf::from(value)),
            Some("--capacity-blocks") if capacity_blocks.is_none() => {
                capacity_blocks = value.to_str().and_then(|value| value.parse::<u64>().ok());
                if capacity_blocks.is_none() {
                    return Err("--capacity-blocks must be a decimal u64");
                }
            }
            Some("--logical-block-bytes") if logical_block_bytes.is_none() => {
                logical_block_bytes = value.to_str().and_then(|value| value.parse::<u32>().ok());
                if logical_block_bytes.is_none() {
                    return Err("--logical-block-bytes must be a decimal u32");
                }
            }
            Some("--store-id") if store_id.is_none() => {
                store_id = value.to_str().and_then(parse_store_id);
                if store_id.is_none() {
                    return Err("--store-id must contain exactly 64 hexadecimal digits");
                }
            }
            _ => return Err("unknown or duplicate argument"),
        }
    }
    Ok(Arguments {
        output: output.ok_or("missing --output")?,
        capacity_blocks: capacity_blocks.ok_or("missing --capacity-blocks")?,
        logical_block_bytes: logical_block_bytes.ok_or("missing --logical-block-bytes")?,
        store_id: store_id.ok_or("missing --store-id")?,
    })
}

fn parse_store_id(value: &str) -> Option<[u8; 32]> {
    if value.len() != 64 {
        return None;
    }
    let mut id = [0u8; 32];
    for (index, byte) in id.iter_mut().enumerate() {
        let start = index * 2;
        *byte = u8::from_str_radix(&value[start..start + 2], 16).ok()?;
    }
    Some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_id_is_exact_hex() {
        assert_eq!(parse_store_id(&"51".repeat(32)), Some([0x51; 32]));
        assert_eq!(parse_store_id("51"), None);
        assert_eq!(parse_store_id(&"gg".repeat(32)), None);
    }
}
