"""Compile the current PM argv functions against a bounds-checked host memory seam."""

import pathlib
import re
import subprocess
import tempfile


ROOT = pathlib.Path(__file__).resolve().parents[4]
pm = (ROOT / "crates/sos-services/src/bin/service_pm.rs").read_text()
functions = []
for name in ("argv_scan", "write_argv_block_at"):
    match = re.search(rf"(?ms)^fn {name}\(.*?^\}}", pm)
    if match is None:
        raise SystemExit(f"missing PM function: {name}")
    functions.append(match.group())

harness = r'''
#![forbid(unsafe_code)]
use std::cell::RefCell;
const MEGAPAGE: usize = 2 * 1024 * 1024;
const ARGC_MAX: usize = 16;
const ARGV_MAX: usize = 1024;
const ARGV_OFF: usize = 0x1_f000;
const IMAGE_VA: usize = 0x4000_0000;
const SRC: usize = 0x1000;
const GUARD: usize = ARGV_OFF + ARGV_MAX;
std::thread_local! {
    static MEMORY: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static WRITES: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}
fn vread8(va: usize) -> u8 { MEMORY.with(|m| m.borrow()[va]) }
fn vwrite8(va: usize, b: u8) {
    MEMORY.with(|m| m.borrow_mut()[va] = b);
    WRITES.with(|w| w.borrow_mut().push(va));
}
fn vwrite32(va: usize, v: u32) {
    for (i, b) in v.to_le_bytes().iter().enumerate() { vwrite8(va + i, *b); }
}
__PM_FUNCTIONS__
fn check(label: &str, input: &[u8], expected: Option<usize>) {
    MEMORY.with(|m| {
        let mut bytes = vec![0u8; GUARD + 1];
        bytes[SRC..SRC + input.len()].copy_from_slice(input);
        bytes[GUARD] = 0xa5;
        *m.borrow_mut() = bytes;
    });
    WRITES.with(|w| w.borrow_mut().clear());
    let argc = argv_scan(SRC, 0, input.len());
    assert_eq!(argc, expected, "{label}: admission");
    if let Some(argc) = argc {
        write_argv_block_at(0, argc, SRC, 0, input.len());
    }
    let writes = WRITES.with(|w| w.borrow().clone());
    assert!(writes.iter().all(|at| *at < GUARD), "{label}: out-of-bounds write");
    if expected.is_none() { assert!(writes.is_empty(), "{label}: rejected argv published"); }
    assert_eq!(MEMORY.with(|m| m.borrow()[GUARD]), 0xa5, "{label}: guard");
    println!("{label}: argc={argc:?} writes={} guard=intact", writes.len());
}
fn main() {
    check("unterminated_1016", &[b'x'; 1016], None);
    let mut exact = [b'x'; 1016]; exact[1015] = 0;
    check("terminated_exact_1024", &exact, Some(1));
    let mut over = [b'x'; 1017]; over[1016] = 0;
    check("terminated_over_1024", &over, None);
    check("empty", b"", Some(0));
    check("empty_segments", b"\0a\0\0b\0", Some(2));
    let sixteen = b"x\0".repeat(16);
    check("argc_16", &sixteen, Some(16));
    let seventeen = b"x\0".repeat(17);
    check("argc_17", &seventeen, None);
    assert_eq!(argv_scan(SRC, usize::MAX, 2), None);
    assert_eq!(argv_scan(SRC, MEGAPAGE - 1, 2), None);
    println!("source_offset_overflow: rejected");
    check("roundtrip", b"alpha\0beta\0", Some(2));
    MEMORY.with(|m| {
        let bytes = m.borrow();
        assert_eq!(&bytes[ARGV_OFF + 12..ARGV_OFF + 23], b"alpha\0beta\0");
        assert_eq!(u32::from_le_bytes(bytes[ARGV_OFF + 4..ARGV_OFF + 8].try_into().unwrap()),
            (IMAGE_VA + ARGV_OFF + 12) as u32);
    });
    println!("roundtrip: strings and absolute pointer verified");
}
'''.replace("__PM_FUNCTIONS__", "\n\n".join(functions))

with tempfile.TemporaryDirectory(prefix="scriptos-pm-argv-") as directory:
    source = pathlib.Path(directory) / "proof.rs"
    binary = pathlib.Path(directory) / "proof"
    source.write_text(harness)
    subprocess.run(["rustc", "--edition=2021", "-O", str(source), "-o", str(binary)], check=True)
    subprocess.run([str(binary)], check=True)
