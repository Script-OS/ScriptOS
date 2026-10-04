#!/usr/bin/env python3
"""Read-only evidence verifier. Does not compile or execute archived OS code."""
import argparse, hashlib, json, pathlib, re, zipfile

E = pathlib.Path(__file__).resolve().parent
ROOT = E.parents[5]
def sha(b): return hashlib.sha256(b).hexdigest()
parser = argparse.ArgumentParser()
parser.add_argument('--current', action='store_true')
opt = parser.parse_args()
manifest = json.loads((E / 'manifest.json').read_text())
for r in manifest['members']:
    b = (E / r['path']).read_bytes()
    assert len(b) == r['bytes'] and sha(b) == r['sha256'], r['path']
assert manifest['member_count'] == len(manifest['members'])
groups = [('inputs.zip', 'input-index.json', 364),
          ('supplement-inputs.zip', 'supplement-index.json', 6),
          ('late-fs-inputs.zip', 'late-fs-index.json', 5)]
drift, counts = {}, {}
with zipfile.ZipFile(E / 'checks.zip') as checks:
    assert len(checks.namelist()) == len(set(checks.namelist()))
    for archive, name, expected in groups:
        rows = json.loads(checks.read(name))['inputs']
        assert len(rows) == expected and len({r['path'] for r in rows}) == expected
        counts[archive] = expected
        with zipfile.ZipFile(E / archive) as z:
            assert len(z.namelist()) == expected and set(z.namelist()) == {r['path'] for r in rows}
            for r in rows:
                b = z.read(r['path'])
                assert len(b) == r['bytes'] and sha(b) == r['sha256'], (archive, r['path'])
            if opt.current:
                drift[archive] = [r['path'] for r in rows if not (ROOT / r['path']).is_file()
                    or sha((ROOT / r['path']).read_bytes()) != r['sha256']]
    index = json.loads(checks.read('input-index.json'))
    source = [r for r in index['inputs'] if r['source_or_build_input']]
    assert len(source) == 327 and all(r['equals_head'] for r in source)
    assert len(index['reachable_path_crate_manifests']) == 12
    commands = json.loads(checks.read('commands.json'))
    assert len(commands) == 9
    assert all(c['rc'] == 0 and not c['before_drift'] and not c['after_drift'] for c in commands)
    strict = [c for c in commands if '--strict' in c['argv']]
    assert len(strict) == 6 and all('validate' in c['argv'] for c in strict)
    census = json.loads(checks.read('test-census.json'))
    actual_tests = []
    for name, expected in [('02-gateway-tests', 19), ('03-materializer-first-initialize-failure', 1)]:
        b = checks.read(name + '.stdout')
        tests = re.findall(r'^test (\S+) \.\.\. ok$', b.decode(), re.M)
        result = re.search(r'^test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out;', b.decode(), re.M)
        assert len(tests) == expected and result and int(result[1]) == expected
        assert all(int(result[k]) == 0 for k in [2, 3, 4])
        assert tests == census['commands'][name]['tests']
        assert sha(b) == census['commands'][name]['stdout_sha256']
        assert int(result[5]) == census['commands'][name]['filtered_out']
        actual_tests.extend(tests)
    assert len(set(actual_tests)) == census['unique_original_tests'] == 20
    assert '--exact' in commands[2]['argv'] and actual_tests[-1] in commands[2]['argv']
    assert census['commands']['02-gateway-tests']['filtered_out'] == 1079
    results = json.loads(checks.read('results.json'))
    assert results['head'] == index['head'] == manifest['baseline_head']
    assert results['commands'] == 9 and results['unique_original_tests'] == 20
    assert results['strict_commands'] == 6 and results['qemu_runs'] == 0 and not results['source_drift']
    assert results['host_test_thread_stack_bytes'] == 33554432 and not results['guest_stack_changes']
    scope = json.loads(checks.read('scope.json'))
    assert len(scope['boot_items']) == 12 and len(scope['m1_tail_items']) == 13
    assert scope['item_count'] == 25 and scope['new_confirmed_findings'] == 0
    comparison = json.loads(checks.read('luna-capture-comparison.json'))
    assert comparison['compared_documents'] == 10 and comparison['all_match_root_frozen_bytes']
    luna = json.loads(checks.read('luna-inventory.json'))
    lookup = {r['path']: r for r in index['inputs']}
    assert len(luna['capture']['files_before']) == 10
    for path, r in luna['capture']['files_before'].items():
        assert r['sha256'] == luna['capture']['files_after'][path]['sha256'] == lookup[path]['sha256']
    cleanup = json.loads(checks.read('cleanup.json'))
    assert cleanup['absent_after'] and not cleanup['foreign_targets_touched']
    assert not (ROOT / cleanup['removed_owned_path']).exists()
    assert cleanup['bytes_before_cleanup'] == manifest['owned_cache_bytes_removed']
pub = json.loads((E / 'publication.json').read_text())
for path, r in pub['owned_documents'].items():
    assert sha((ROOT / path).read_bytes()) == r['sha256'], path
for path, r in pub['navigation'].items():
    text = (ROOT / path).read_text()
    assert all(i['text'] in text for i in r['insertions']), path
    assert all(i['new'] in text and i['old'] not in text for i in r['replacements']), path
print(json.dumps({'archive_verified': True, 'input_group_counts': counts, 'scope_items': 25,
    'original_tests': 20, 'strict_commands': 6, 'qemu_runs': 0,
    'owned_cache_bytes_removed': cleanup['bytes_before_cleanup'],
    'current_drift': drift if opt.current else 'not requested'}, ensure_ascii=False))
