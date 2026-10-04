#!/usr/bin/env python3
"""Verify frozen review bytes; never import or run any archived code/artifact."""
import argparse, hashlib, json, pathlib, re, zipfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[5]
def sha(data): return hashlib.sha256(data).hexdigest()
def read_json(path): return json.loads(path.read_text())
parser = argparse.ArgumentParser()
parser.add_argument('--current', action='store_true')
args = parser.parse_args()
manifest = read_json(HERE / 'manifest.json')
assert len(manifest['members']) == 6
for name, item in manifest['members'].items():
    raw = (HERE / name).read_bytes()
    assert len(raw) == item['bytes'] and sha(raw) == item['sha256'], name
scope = read_json(HERE / 'scope.json')
index = read_json(HERE / 'input-index.json')
pub = read_json(HERE / 'publication.json')
drift = []
with zipfile.ZipFile(HERE / 'inputs.zip') as inputs, zipfile.ZipFile(HERE / 'checks.zip') as checks:
    assert len(index['inputs']) == 25
    assert sum(item['equal_head'] for item in index['inputs'].values()) == 24
    assert [path for path, item in index['inputs'].items() if not item['equal_head']] == ['docs/decisions/index.md']
    for path, item in index['inputs'].items():
        raw = inputs.read(path)
        assert len(raw) == item['bytes'] and sha(raw) == item['sha256']
        assert item['equal_head'] == (item['sha256'] == item['baseline_head_sha256'])
        if args.current and sha((ROOT / path).read_bytes()) != item['sha256']: drift.append(path)
    assert len(pub['supplemental_publication_inputs']) == 7
    for path, item in pub['supplemental_publication_inputs'].items():
        raw = inputs.read('publication-only/' + path)
        assert len(raw) == item['bytes'] and sha(raw) == item['sha256']
    commands = json.loads(checks.read('commands.json'))
    assert len(commands) == 10 and all(command['rc'] == 0 and command['input_drift'] == [] for command in commands)
    assert sum('--strict' in command['argv'] for command in commands) == 2
    expected_suites = {'02-replacement-fifteen': 15, '03-provider-seventeen': 17,
                       '04-transitive-ten': 10, '07-original-ten-in-observer': 10, '08-six-new-observations': 6}
    for name, count in expected_suites.items():
        output = checks.read(name + '.stdout').decode()
        assert f'{count} passed; 0 failed;' in output
    original_test_names = set()
    for name in ['02-replacement-fifteen', '03-provider-seventeen', '04-transitive-ten']:
        original_test_names.update(re.findall(r'^test ([a-z_]+) \.\.\. ok$', checks.read(name + '.stdout').decode(), re.M))
    assert len(original_test_names) == 22
    excerpts = json.loads(checks.read('fixture/excerpts.json'))
    assert len(excerpts['records']) == 19
    assert sum(record['kind'] == 'function' for record in excerpts['records']) == 9
    for record in excerpts['records']:
        source = inputs.read(record['source'])
        assert sha(source) == record['source_sha256']
        raw = b''.join(source.splitlines(keepends=True)[record['start_line'] - 1:record['end_line']])
        assert len(raw) == record['bytes'] and sha(raw) == record['sha256'], record['name']
        target = 'protocol_fixture.rs' if record['source'].endswith('/lib.rs') else ('registry_fixture.rs' if record['source'].endswith('service_ipc_reg.rs') else 'assembler_fixture.rs')
        assert raw in checks.read('fixture/' + target)
    for name, expected_sha in excerpts['generated'].items(): assert sha(checks.read('fixture/' + name)) == expected_sha
    base_host = inputs.read('openspec/changes/legacy-assembler-transitive-withdrawal/tests/host.rs')
    assert checks.read('fixture/host.rs') == base_host + b'\n' + checks.read('observations.rs')
    observations = json.loads(checks.read('observations.json'))
    assert len(observations) == 6 and sum(item['different'] for item in observations) == 3
    A, B, C = 0x11111111, 0x22222222, 0x33333333
    wrong_names = {'provider-returns-after-removal', 'removed-provider-handoff-new-entry', 'removed-provider-handoff-revised-entry'}
    control_names = {'changed-consumers-restore', 'provider-stays-absent', 'same-entry-revision-replacement'}
    assert {item['name'] for item in observations} == wrong_names | control_names
    output = checks.read('08-six-new-observations.stdout').decode()
    parsed = [json.loads(line.split('OBS_JSON=', 1)[1]) for line in output.splitlines() if 'OBS_JSON=' in line]
    assert parsed == observations
    for item in observations:
        if item['name'] in wrong_names:
            assert item['different'] and item['incremental_keys'] == [A] and item['cold_keys'] == [A, B, C]
            assert item['incremental_b_inactive'] and item['incremental_c_inactive']
            assert not item['incremental_b_failed'] and not item['incremental_c_failed']
            assert item['b_bind_count'] == 0 and item['c_bind_count'] == 0
            assert item['cold_b_active'] and item['cold_c_active']
        else:
            assert not item['different'] and item['incremental_keys'] == item['cold_keys']
    binary = checks.read('observer')
    assert len(binary) == scope['archived_binary']['bytes'] and sha(binary) == scope['archived_binary']['sha256']
    cleanup = json.loads(checks.read('cleanup.json'))
    assert cleanup['bytes_removed'] == len(binary) and cleanup['own_binary_removed_after_archive_readback']
    assert cleanup['no_cargo_cache_created'] and cleanup['foreign_targets_untouched']
    assert len(pub['owned_documents']) == 5
    for path, item in pub['owned_documents'].items():
        raw = checks.read('owned-documents/' + path)
        assert len(raw) == item['bytes'] and sha(raw) == item['sha256']
        if args.current:
            assert sha((ROOT / path).read_bytes()) == item['sha256']
            for link in re.findall(r'\]\(([^)]+)\)', raw.decode()):
                if not link.startswith(('https:', 'http:', '#')): assert (ROOT / path).parent.joinpath(link.split('#')[0]).exists(), link
    tasks = checks.read('owned-documents/openspec/changes/legacy-assembler-inactive-consumer-reconciliation/tasks.md').decode()
    assert tasks.count('- [ ]') == 4 and tasks.count('- [x]') == 0
    report = checks.read('owned-documents/openspec/changes/poc-to-target-cutover/reviews/20261004-assembler-inactive-consumers.md').decode()
    assert len(re.findall(r'^\| IR\d\d \|', report, re.M)) == 20
    assert len(pub['navigation']) == 2
    if args.current:
        for path, item in pub['navigation'].items():
            text = (ROOT / path).read_text()
            if sha(text.encode()) != item['working_after_sha256']: drift.append(path)
            for addition in reversed(item['insertions']):
                assert text.count(addition['text']) == 1
                text = text.replace(addition['text'], '', 1)
            assert sha(text.encode()) == item['working_before_sha256']
    assert scope['successful_commands'] == 10 and scope['wrong_current'] == 3 and scope['controls'] == 3
    assert scope['initial_preflight_failure']['tests_started'] is False
assert not drift, drift
print(json.dumps({'verified': True, 'clauses': 20, 'inputs': 25, 'head_equal': 24, 'excerpts': 19,
                  'original_suites': [15, 17, 10], 'unique_original_tests': 22,
                  'host_observations': 6, 'wrong_current': 3, 'controls': 3, 'commands': 10,
                  'strict': 2, 'new_proposals': 1, 'unchecked_tasks': 4, 'current_input_drift': drift,
                  'limits': 'byte verification only; no archived code/artifact executed, no Cargo/RV64/QEMU/guest/formal or ordinary app-deps validation'}))
