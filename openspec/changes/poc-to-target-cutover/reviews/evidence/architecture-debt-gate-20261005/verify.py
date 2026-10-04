"""Read back frozen bytes/recorded observations, without rerunning checks or tests."""
import argparse, hashlib, json, pathlib, zipfile
E = pathlib.Path(__file__).resolve().parent
ROOT = E.parents[5]
def sha(data): return hashlib.sha256(data).hexdigest()
parser = argparse.ArgumentParser(); parser.add_argument('--current', action='store_true')
args = parser.parse_args()
manifest = json.loads((E / 'manifest.json').read_text())
value = (E / 'bundle.zip').read_bytes()
assert len(value) == manifest['bundle']['bytes'] and sha(value) == manifest['bundle']['sha256']
with zipfile.ZipFile(E / 'bundle.zip') as z:
    assert len(z.namelist()) == len(set(z.namelist())) == manifest['member_count']
    assert set(z.namelist()) == set(manifest['members'])
    for name, record in manifest['members'].items():
        assert not name.startswith('/') and '..' not in pathlib.PurePosixPath(name).parts
        data = z.read(name)
        assert len(data) == record['bytes'] and sha(data) == record['sha256'], name
    controls = json.loads(z.read('controls/inventory.json'))
    assert controls['source_hashes_unchanged'] and len(controls['commands']) == 7
    for cmd in controls['commands']:
        for kind in ['stdout', 'stderr']:
            name = 'controls/' + pathlib.PurePosixPath(cmd[kind + '_file']).name
            assert sha(z.read(name)) == cmd[kind + '_sha256']
    runs = {r['name']: r for r in controls['commands']}
    assert runs['error-default-diagnostic']['returncode'] == 0
    assert runs['error-expect-zero-diagnostic']['returncode'] == 0
    assert runs['error-expect-zero-diagnostic']['report_claims_architecture_zero']
    assert runs['no-match-default']['returncode'] == 0
    assert runs['single-category-default']['returncode'] == runs['single-category-expect-zero']['returncode'] == 1
    assert controls['real_rg_unreadable_fixture']['returncode'] == 2
    inv = json.loads(z.read('census/inventory.json'))
    assert inv['current_eligible_file_count'] == 453 and inv['historical_eligible_file_count'] == 156
    assert inv['current_inputs_unchanged'] and inv['all_current_default_details_equal_root_live_receipts']
    for record in inv['current_inputs']:
        data = z.read('census/inputs/current/' + record['path'])
        assert len(data) == record['bytes_before'] and sha(data) == record['sha256_before']
    for record in inv['historical_inputs']:
        data = z.read('census/inputs/historical/' + record['path'])
        assert len(data) == record['bytes'] and sha(data) == record['sha256']
    assert len(inv['checker_runs']) == 4
    assert inv['checker_counts']['historical-default']['pid_message_ipc']['current'] == 812
    assert inv['checker_counts']['current-default']['pid_message_ipc']['current'] == 847
    assert inv['checker_counts']['current-default']['raw_hpa_gpa']['current'] == 626
    receipts = json.loads(z.read('doc-repair-receipts/inventory.json'))
    assert len(receipts['commits']) == 2
    assert all(c['tasks']['checked'] == 3 and c['tasks']['unchecked'] == 0 for c in receipts['commits'])
    strict = json.loads(z.read('checks/strict-results.json'))
    assert len(strict) == 6 and all(r['rc'] == 0 for r in strict)
    for name in ['architecture-debt-scan-error-propagation', 'architecture-debt-observation-scope']:
        tasks = z.read('spec-inputs/openspec/changes/' + name + '/tasks.md').decode()
        assert tasks.count('- [ ]') == 4 and '- [x]' not in tasks
    cleanup = json.loads(z.read('cache-cleanup/after.json'))
    assert cleanup['retained_final_elf_count'] == 28 and cleanup['retained_final_elfs_unchanged']
pub = json.loads((E / 'publication.json').read_text())
if args.current:
    for path, record in pub['owned_documents'].items():
        data = (ROOT / path).read_bytes()
        assert len(data) == record['bytes'] and sha(data) == record['sha256'], path
    for path, nav in pub['navigation'].items():
        value = (ROOT / path).read_text()
        assert all(value.count(r['new']) == 1 for r in nav.get('replacements', [])), path
        assert all(value.count(i['text']) == 1 for i in nav['insertions']), path
print(json.dumps({'ok': True, 'members': manifest['member_count'], 'two_findings_proposed': True,
                  'source_inputs': 609, 'recorded_shell_executions': 14, 'strict_projects': 6,
                  'current_owned_checked': args.current, 'checks_reexecuted': False}))
