#!/usr/bin/env python3
"""Read-only archive verification; never execute archived scripts or extract files."""
from pathlib import Path, PurePosixPath
import argparse, hashlib, json, tarfile

parser = argparse.ArgumentParser()
parser.add_argument('--current', action='store_true', help='also compare the final108 and excluded owner hashes with this checkout')
args = parser.parse_args()
base = Path(__file__).resolve().parent
manifest = json.loads((base/'manifest.json').read_text())
def sha(b): return hashlib.sha256(b).hexdigest()
archive = base/manifest['archive']['file']
assert archive.stat().st_size == manifest['archive']['bytes']
assert sha(archive.read_bytes()) == manifest['archive']['sha256']
with tarfile.open(archive,'r:gz') as tar:
    members = tar.getmembers()
    names = [m.name for m in members]
    assert len(names) == len(set(names)) == manifest['archive']['members']
    assert all(m.isfile() and not PurePosixPath(m.name).is_absolute() and '..' not in PurePosixPath(m.name).parts for m in members)
    data = {m.name: tar.extractfile(m).read() for m in members}
assert set(data) == {r['path'] for r in manifest['member_records']}
for r in manifest['member_records']:
    b = data[r['path']]
    assert len(b) == r['bytes'] and sha(b) == r['sha256']
initial = json.loads(data['freeze.json'])
final = json.loads(data['final-freeze.json'])
assert initial['baseline'] == final['baseline'] == manifest['baseline']
assert len(initial['source_records']) == len(final['source_records']) == 108
for prefix, records in [('inputs/',initial['source_records']),('final-inputs/',final['source_records'])]:
    for r in records:
        assert len(data[prefix+r['path']]) == r['bytes'] and sha(data[prefix+r['path']]) == r['sha256']
changed = [r['path'] for r in final['source_records'] if data['inputs/'+r['path']] != data['final-inputs/'+r['path']]]
assert set(changed) == {r['path'] for r in final['deltas']}
assert len(changed) == manifest['final_doc_delta_count'] == 21
qa = json.loads(data['mechanical-final/inventory.json'])
assert qa['counts'] == manifest['final_check_counts']
assert qa['head_stable'] and qa['counts']['worktree_matches_before'] == qa['counts']['worktree_matches_after'] == 108
assert qa['counts']['strict_commands'] == qa['counts']['strict_rc0'] == 14
assert qa['counts']['m1_slice_headings'] == 46
assert qa['counts']['relative_links'] == qa['counts']['candidate_git_linked']
for c in qa['commands']:
    assert c['returncode'] == 0 and c['argv'][0:2] == ['openspec','validate'] and c['argv'][-1] == '--strict'
    for k in ['stdout','stderr']:
        assert sha(data['mechanical-final/'+c[k+'_file']]) == c[k+'_sha256']
result = {'success':True,'members':len(data),'initial_files':108,'final_files':108,'changed_docs':len(changed),'final_strict_rc0':14,'m1_slices':46,'runtime_executions':0}
if args.current:
    root = base.parents[5]
    checked = manifest['final_source_records'] + manifest['excluded_owner_records']
    drift = [r['path'] for r in checked if not (root/r['path']).is_file() or sha((root/r['path']).read_bytes()) != r['sha256']]
    result.update(current_paths=len(checked),current_drift=drift)
    assert not drift, drift
print(json.dumps(result,ensure_ascii=False,indent=2))
