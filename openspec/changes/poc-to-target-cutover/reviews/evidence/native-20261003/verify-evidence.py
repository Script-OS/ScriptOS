#!/usr/bin/env python3
"""Verify this audit's archived bytes and their current original inputs."""
import hashlib
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[5]


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


facts = json.loads((HERE / 'native-fixture-facts.json').read_text())
assert not facts['errors']
assert len(facts['native_abi_notes']) == 16
for row in facts['native_abi_notes']:
    path = Path(row['file'])
    assert sha(path) == row['sha256'], path
    assert row['owner_type1_match_count'] == 1
    n = row['notes'][0]
    assert n['magic_matches_SOSNABI1'] and n['length_is_256']
    assert (n['kernel_abi_offset72_u32le'], n['trap_abi_offset76_u16le'],
            n['startup_abi_offset78_u16le']) == (10, 1, 2)
    assert bytes.fromhex(n['native_abi_id_56_72_hex']) == b'SOS.RV64.ABI.v2\0'
assert len(facts['verneed_fixtures']) == 2
for row in facts['verneed_fixtures']:
    assert sha(Path(row['file'])) == row['sha256']
    assert row['dt_verneednum'] == 2 and row['all_ranges_disjoint']
    assert row['layout_labels'] == ['H0', 'H1', 'A0.0', 'A1.0']
    assert [r['vn_next'] for r in row['records']] == [16, 0]
    assert [r['vn_aux'] for r in row['records']] == [32, 32]
assert (HERE / 'rc.txt').read_text().strip() == '0'
assert '8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out' in (HERE / 'stdout.log').read_text()
for line in (HERE / 'input-sha256.txt').read_text().splitlines():
    digest, rel = line.split('  ', 1)
    assert sha(ROOT / rel) == digest, rel
assert not (ROOT / 'target/os-review-20261003/native-version-cargo').exists()
extra = [
    'docs/interfaces/kernel-abi/native-abi-v10.0.md',
    'docs/interfaces/storage-formats/native-notes-v1.0.md',
    'docs/interfaces/storage-formats/native-semantic-profile-v1.0.md',
    'docs/architecture/execution/native-elf.md',
    'docs/architecture/storage/namespace-layout.md',
    'crates/shared/src/native_notes.rs',
    'crates/shared/src/native_profile.rs',
    'crates/shared/src/kernel_abi.rs',
    'crates/packaging/src/native_load_plan.rs',
    'crates/packaging/src/dependency_bindings.rs',
    'crates/packaging/src/namespace_bindings.rs',
    'crates/packaging/src/namespace_projection.rs',
    'openspec/changes/poc-to-target-cutover/native-code-closure-design.md',
    'crates/sos-kernel/src/formal_runtime.rs',
    'crates/sos-kernel/src/formal_trap.S',
    'crates/boot/verify-formal-abi.sh',
]
entries = []
for p in sorted(HERE.rglob('*')):
    if p.is_file() and p.name != 'manifest.json':
        entries.append({'path': str(p.relative_to(HERE)), 'bytes': p.stat().st_size, 'sha256': sha(p)})
manifest = {
    'source_head': (HERE / 'head.txt').read_text().strip(),
    'scope': 'host dynamic parser tests and read-only ELF byte extraction; no QEMU or runtime admission',
    'tests': {'rc': 0, 'passed': 8, 'failed': 0},
    'fixture_count': 16,
    'version_chain_fixture_count': 2,
    'current_original_input_hashes_verified': True,
    'owned_cargo_cache_absent': True,
    'additional_reviewed_inputs': [{'path': p, 'sha256': sha(ROOT / p)} for p in extra],
    'files': entries,
}
(HERE / 'manifest.json').write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + '\n')
for row in manifest['files']:
    path = HERE / row['path']
    assert path.stat().st_size == row['bytes'] and sha(path) == row['sha256']
print(json.dumps({'files': len(entries), 'bytes': sum(x['bytes'] for x in entries),
                  'source_head': manifest['source_head'], 'tests_passed': 8,
                  'fixture_count': 16, 'source_and_fixture_hashes_verified': True}))
