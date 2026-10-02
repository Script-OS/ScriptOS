"""只读验证原输入、实际跑名与日志；源代码变化后在原 baseline checkout 复核。"""
from datetime import datetime
from pathlib import Path
import gzip
import hashlib
import json
import re
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[5]
manifest = json.loads((HERE / 'manifest.json').read_text())


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


assert {p.name for p in HERE.iterdir() if p.is_file() and p.name != 'manifest.json'} == {
    entry['path'] for entry in manifest['evidence_files']}
for entry in manifest['evidence_files']:
    raw = (HERE / entry['path']).read_bytes()
    assert len(raw) == entry['size'] and sha(raw) == entry['sha256'], entry['path']
    if 'original' in entry:
        original = gzip.decompress(raw)
        assert len(original) == entry['original']['size'] and sha(original) == entry['original']['sha256']
for entry in manifest['unchanged_inputs']:
    raw = (ROOT / entry['path']).read_bytes()
    baseline = subprocess.check_output(['git', 'show', f"{manifest['baseline_head']}:{entry['path']}"], cwd=ROOT)
    assert raw == baseline and len(raw) == entry['size'] and sha(raw) == entry['sha256'], entry['path']
before = (HERE / 'before.txt').read_text().splitlines()
after = (HERE / 'after.txt').read_text().splitlines()
# The agent appended the independent tracked-input diff RC only to the post-run observation.
# Compare the actual HEAD/hash records and separately validate that status, preserving raw bytes.
assert after[:-1] == before and after[-1] == 'tracked_input_diff_from_HEAD_rc=0'
assert before[0] == 'HEAD=' + manifest['baseline_head'] and len(before) == 15
for line in before[1:]:
    digest, path = line.split('  ', 1)
    assert digest == sha((ROOT / path).read_bytes())
inventory = (HERE / 'fault-dispatch-evidence-inventory.md').read_text()
for path, digest in re.findall(r'\| `(crates/[^`]+|docs/[^`]+)` \| `([0-9a-f]{64})`', inventory):
    assert sha((ROOT / path).read_bytes()) == digest
names = set()
attempt_names = []
panic_count = 0
for attempt in manifest['attempts']:
    meta = (HERE / attempt['meta']).read_text()
    assert re.search(r'^rc=0$', meta, re.M) and 'RUST_MIN_STACK=67108864' in meta
    assert 'CARGO_TARGET_DIR=' in meta
    times = dict(re.findall(r'^(start_utc|end_utc)=(.+)$', meta, re.M))
    assert datetime.fromisoformat(times['start_utc'].replace('Z', '+00:00')) <= datetime.fromisoformat(times['end_utc'].replace('Z', '+00:00'))
    out = (HERE / attempt['stdout']).read_text()
    passed = set(re.findall(r'^test (\S+) \.\.\. ok$', out, re.M))
    assert len(passed) == attempt['passed'] and not names.intersection(passed)
    assert f"{attempt['passed']} passed; 0 failed; 0 ignored; 0 measured; {attempt['filtered']} filtered out" in out
    names.update(passed)
    attempt_names.append(passed)
    panic_count += gzip.decompress((HERE / attempt['stderr']).read_bytes()).decode().count('panicked at')
initial = {line.split('\t')[0] for line in (HERE / 'exact-tests.txt').read_text().splitlines() if '\t' in line}
final46 = {line.split('\t')[0] for line in (HERE / 'exact-tests-final.txt').read_text().splitlines() if '\t' in line}
assert len(initial) == len(final46) == 46 and final46 == attempt_names[0] | attempt_names[1]
missing = initial - attempt_names[0]
assert len(missing) == 2 and all('boot_generation_ledger::tests::' in name for name in missing)
assert {name.replace('::tests::', '::runtime_gate_tests::') for name in missing} == attempt_names[1]
executed = (HERE / 'executed-tests.txt').read_text().splitlines()
assert executed[0] == 'exact_manifest=46 executed_ok=46 unique=46 missing=0 extra=0'
assert set(executed[1:]) == final46
final47 = {line.split('\t')[0] for line in (HERE / 'exact-tests-47-final.txt').read_text().splitlines() if '\t' in line}
assert len(names) == manifest['host_tests_unique'] == 47 and final47 == names
retention_name = 'fault::tests::fault_pull_retains_trap_until_receive_commit_and_delivers_once'
assert attempt_names[2] == {retention_name} and final47 - final46 == {retention_name}
assert (HERE / 'before-pull-retention.txt').read_bytes() == (HERE / 'after-pull-retention.txt').read_bytes()
fault_source = (ROOT / 'crates/sos-kernel/src/fault.rs').read_text()
window_names = set()
for match in re.finditer(r'#\[test\]\s+fn\s+(\w+)\s*\(', fault_source):
    # Use the function declaration position, including a test whose attribute precedes the window.
    declaration = fault_source.index('fn ', match.start(), match.end())
    line = fault_source[:declaration].count('\n') + 1
    if 17454 <= line <= 18874:
        window_names.add('fault::tests::' + match.group(1))
assert len(window_names) == 33 and window_names <= names
assert panic_count == manifest['caught_invariant_panics'] == 1
err = gzip.decompress((HERE / 'test.stderr.gz').read_bytes()).decode()
assert 'fault::fault_ipc_tests::prepared_terminal_requires_frozen_domain_and_consumes_exact_pending_record' in err
assert 'crates/sos-kernel/src/fault.rs:11028' in err
assert 'cleanup=CONFIRMED absent' in (HERE / 'cleanup-result.txt').read_text()
assert not (ROOT / manifest['owned_target']).exists()
assert str(manifest['owned_target_cleanup_before_kib']) in (HERE / 'cleanup-du.txt').read_text()
assert 'cleanup=CONFIRMED absent' in (HERE / 'cleanup2-result.txt').read_text()
assert str(manifest['owned_target_second_cleanup_before_kib']) in (HERE / 'cleanup2-du.txt').read_text()
task = json.loads((HERE / 'pager-task-input.json').read_text())
plan = subprocess.check_output(['git', 'show', f"{manifest['baseline_head']}:{task['path']}"], cwd=ROOT)
assert sha(plan) == task['source_sha256']
assert ''.join(plan.decode().splitlines(keepends=True)[task['first_line'] - 1:task['last_line']]) == task['text']
assert sha(task['text'].encode()) == task['excerpt_sha256']
delivery = json.loads((HERE / 'delivery-checks.json').read_text())
assert delivery['initial_checks_sha256'] == sha((HERE / delivery['initial_checks']).read_bytes())
final_links = delivery['final_link_and_scope_checks']['summary']['final_link_check']
assert final_links == {'files_checked': 6, 'local_file_links_checked': 74, 'broken_links': []}
staged = delivery['staged_scope_and_diff_checks']
assert staged['staged_path_count'] == len(staged['staged_paths']) == 47
assert staged['only_openspec'] and all(path.startswith('openspec/') for path in staged['staged_paths'])
assert staged['checks'][0]['rc'] == 2 and staged['checks'][1]['rc'] == 0
assert len(staged['raw_stdout_exclusions']) == 3
print(json.dumps({'evidence_files': len(manifest['evidence_files']),
                  'unchanged_inputs': len(manifest['unchanged_inputs']),
                  'commands': 3, 'host_tests_unique_passed': len(names),
                  'first_selection_missed_filters': len(missing), 'caught_invariant_panics': panic_count,
                  'selection_attribute_line_boundary_corrected': True,
                  'riscv_trap_or_copy_or_fence_executed': False, 'implementation_repairs': 0,
                  'owned_cargo_target_absent': True}, ensure_ascii=False))
