#!/usr/bin/env python3
"""Verify preserved host observations; this never runs Cargo or proves a repair."""
import datetime
import gzip
import hashlib
import json
from pathlib import Path
import re
import subprocess

EVIDENCE = Path(__file__).resolve().parent
ROOT = Path(subprocess.check_output(['git', 'rev-parse', '--show-toplevel'], cwd=EVIDENCE, text=True).strip())
manifest = json.loads((EVIDENCE / 'manifest.json').read_text())
baseline = manifest['baseline_head']

def sha(data):
    return hashlib.sha256(data).hexdigest()

def at_baseline(path):
    return subprocess.check_output(['git', 'show', baseline + ':' + path], cwd=ROOT)

files = {p.relative_to(EVIDENCE).as_posix() for p in EVIDENCE.rglob('*') if p.is_file() and p.name != 'manifest.json'}
assert files == {item['path'] for item in manifest['evidence_files']}, 'evidence file-set mismatch'
for item in manifest['evidence_files']:
    data = (EVIDENCE / item['path']).read_bytes()
    assert len(data) == item['bytes'] and sha(data) == item['sha256'], item['path']
    if 'original_sha256' in item:
        original = gzip.decompress(data)
        assert len(original) == item['original_bytes'] and sha(original) == item['original_sha256'], item['path']
for item in manifest['unchanged_inputs']:
    data = (ROOT / item['path']).read_bytes()
    assert data == at_baseline(item['path']), item['path']
    assert len(data) == item['bytes'] and sha(data) == item['sha256'], item['path']

plan_path = manifest['task_input']['source']
plan = at_baseline(plan_path)
assert sha(plan) == manifest['task_input']['baseline_source_sha256']
start = plan.index(b'### MM-1 ')
task = plan[start:plan.index(b'### MM-2 ', start)]
assert (EVIDENCE / 'mm1-task-input.txt').read_bytes() == task
assert (ROOT / plan_path).read_bytes().count(task) == 1, 'MM-1 task body changed'

def source_after_insert_only_patch(path):
    lines = (EVIDENCE / path).read_bytes().splitlines(keepends=True)
    assert lines[0] == b'diff --git a/crates/sos-kernel/src/vm.rs b/crates/sos-kernel/src/vm.rs\n'
    source = at_baseline('crates/sos-kernel/src/vm.rs').splitlines(keepends=True)
    output, cursor, additions = [], 0, []
    index = next(i for i, line in enumerate(lines) if line.startswith(b'@@ '))
    while index < len(lines):
        header = re.fullmatch(rb'@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@.*\n', lines[index])
        assert header, 'unexpected patch header'
        old_start = int(header[1]) - 1
        assert old_start > next(i for i, line in enumerate(source) if line == b'mod tests {\n')
        output.extend(source[cursor:old_start])
        cursor = old_start
        old_count = new_count = 0
        index += 1
        while index < len(lines) and not lines[index].startswith(b'@@ '):
            line = lines[index]
            assert line[:1] in (b' ', b'+'), 'patch is not test-only insertion'
            if line[:1] == b' ':
                assert source[cursor] == line[1:], 'patch context mismatch'
                cursor += 1
                old_count += 1
            else:
                additions.append(line[1:])
            output.append(line[1:])
            new_count += 1
            index += 1
        assert old_count == int(header[2] or 1) and new_count == int(header[4] or 1)
    output.extend(source[cursor:])
    return b''.join(output), additions

seen = set()
for command in manifest['commands']:
    directory = EVIDENCE / command['directory']
    meta = (directory / 'test.meta').read_text().splitlines()
    assert meta[0] == command['command'] and meta[-1] == 'rc=0'
    assert 'RUST_MIN_STACK=67108864' in meta
    assert 'CARGO_TARGET_DIR=' + command['owned_target'] in meta
    timestamps = dict(line.split('=', 1) for line in meta[1:] if '=' in line)
    assert datetime.datetime.fromisoformat(timestamps['start_utc']) <= datetime.datetime.fromisoformat(timestamps['end_utc'])
    hashes = []
    for name in ('before.txt', 'after.txt'):
        record = (directory / name).read_text()
        assert record.startswith('HEAD=' + baseline + '\n')
        hashes.append({path: digest for digest, path in re.findall(r'^([0-9a-f]{64})  (.+)$', record, re.MULTILINE)})
    assert hashes[0] == hashes[1], 'test input changed while running'
    hashes_by_path = hashes[0]
    if command['directory'] == 'baseline':
        for path, digest in hashes_by_path.items():
            assert sha(at_baseline(path)) == digest
    else:
        patched, additions = source_after_insert_only_patch(command['patch'])
        assert len(additions) == command['added_test_lines']
        assert sha(patched) == hashes_by_path['crates/sos-kernel/src/vm.rs']
        assert b''.join(additions).count(b'    #[test]\n') == command['patch_test_count']
    stdout = (directory / 'test.stdout').read_text()
    names = re.findall(r'^test (vm::tests::\S+) \.\.\. ok$', stdout, re.MULTILINE)
    assert len(names) == command['passed'] and len(set(names)) == len(names)
    assert not seen.intersection(names)
    seen.update(names)
    footer = f"test result: ok. {command['passed']} passed; 0 failed; 0 ignored; 0 measured; {command['filtered']} filtered out;"
    assert footer in stdout
    stderr = gzip.decompress((directory / 'test.stderr.gz').read_bytes()).decode()
    assert stderr.count('panicked at') == command['caught_panics']
    assert (directory / 'cleanup-result.txt').read_text() == 'cleanup=CONFIRMED absent\n'

archive = json.loads((EVIDENCE / 'archive-state.json').read_text())
assert archive['entry']['attachmentType'] == 'archived_worktree'
assert archive['original_c4_fixture']['attachmentType'] == 'worktree'
environment = json.loads((EVIDENCE / 'environment.json').read_text())
assert all(not value for value in environment['owned_cargo_targets'].values())
assert not environment['worktree_path_exists'] and environment['original_c4_fixture_exists']
assert environment['hardware_rfence_executed'] is False and environment['new_implementation_patch'] is False
assert len(seen) == 63
print(json.dumps({'evidence_files': len(files), 'unchanged_inputs': len(manifest['unchanged_inputs']), 'host_baseline_tests': 60, 'isolated_current_behavior_observations': 3, 'caught_panics': 2, 'implementation_repairs': 0, 'riscv_rfence_executed': False, 'input_and_patch_identity_verified': True}))
