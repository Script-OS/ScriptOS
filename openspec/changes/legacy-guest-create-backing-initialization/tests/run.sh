#!/bin/sh
set -eu

repo_root=$(CDPATH= cd -- "$(dirname -- "$0")/../../../.." && pwd)
tests_dir="$repo_root/openspec/changes/legacy-guest-create-backing-initialization/tests"
tmp_dir=$(mktemp -d "${TMPDIR:-/tmp}/guest-backing-tests.XXXXXX")
trap 'rm -rf "$tmp_dir"' EXIT HUP INT TERM

cp "$tests_dir/observe.rs" "$tmp_dir/"
unzip -p "$repo_root/openspec/changes/poc-to-target-cutover/reviews/evidence/legacy-guest-lifecycle-20261004/checks.zip" context_fixture.rs > "$tmp_dir/context_fixture.rs"
cp "$repo_root/crates/hivebase/src/lifecycle.rs" "$tmp_dir/lifecycle.rs"
cp "$repo_root/crates/hivebase/src/alloc.rs" "$tmp_dir/alloc.rs"
cat >> "$tmp_dir/alloc.rs" <<'RUST'

/// Test-only relocation of the original allocator's first free extent.
pub fn test_override_region(start: usize, size: usize) {
    unsafe {
        (&mut *REGIONS.0.get())[0] = RegionRecord { start, size, in_use: false };
    }
}
pub fn test_override_regions(first_start: usize, first_size: usize, second_start: usize, second_size: usize) {
    unsafe {
        (&mut *REGIONS.0.get())[0] = RegionRecord { start: first_start, size: first_size, in_use: false };
        (&mut *REGIONS.0.get())[7] = RegionRecord { start: second_start, size: second_size, in_use: false };
    }
}
RUST

rustc --version
rustc --edition=2021 --test "$tmp_dir/observe.rs" -o "$tmp_dir/memory-tests"
"$tmp_dir/memory-tests" --test-threads=1
rustc --edition=2021 --test --cfg 'feature="original-allocator"' "$tmp_dir/observe.rs" -o "$tmp_dir/allocator-tests"
"$tmp_dir/allocator-tests" --test-threads=1
