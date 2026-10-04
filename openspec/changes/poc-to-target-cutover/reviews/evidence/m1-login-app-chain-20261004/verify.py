#!/usr/bin/env python3
"""Verify frozen review evidence; never compile, execute ZIP code or run QEMU."""
import argparse, hashlib, json, pathlib, re, zipfile
HERE=pathlib.Path(__file__).resolve().parent
ROOT=HERE.parents[5]
parser=argparse.ArgumentParser()
parser.add_argument('--current',action='store_true')
args=parser.parse_args()

def sha(data): return hashlib.sha256(data).hexdigest()
def read(name): return json.loads((HERE/name).read_text())
manifest=read('manifest.json')
expected={r['path'] for r in manifest['members']}
assert {p.name for p in HERE.iterdir() if p.is_file()}==expected|{'manifest.json'}
for row in manifest['members']:
    data=(HERE/row['path']).read_bytes()
    assert len(data)==row['bytes'] and sha(data)==row['sha256'],row['path']
index=read('input-index.json'); scope=read('scope.json'); pub=read('publication.json')
assert len(index['inputs'])==126
assert sum(r['kind']=='source' for r in index['inputs'])==24
assert sum(not r['tracked'] for r in index['inputs'])==57
assert sum(r['tracked'] and not r['equals_head'] for r in index['inputs'])==24
assert all(r['equals_head'] for r in index['inputs'] if r['kind']=='source')
assert len(index['planned_path_presence'])==17
assert all(not r['exists'] for r in index['planned_path_presence'])
with zipfile.ZipFile(HERE/'inputs.zip') as z:
    assert len(z.namelist())==len(set(z.namelist()))==126
    assert set(z.namelist())=={r['path'] for r in index['inputs']}
    for row in index['inputs']:
        data=z.read(row['path'])
        assert len(data)==row['bytes'] and sha(data)==row['sha256'],row['path']
    frozen_report_inputs={r['path']:z.read(r['path']) for r in index['inputs']}
with zipfile.ZipFile(HERE/'checks.zip') as z:
    assert len(z.namelist())==len(set(z.namelist()))
    commands=json.loads(z.read('commands.json'))
    assert len(commands['commands'])==9
    for row in commands['commands']:
        assert row['rc']==0 and row['before_drift']==row['after_drift']==[]
        assert row['argv'][1:]==['validate',row['change'],'--strict']
        assert 'validation/'+row['stdout'] in z.namelist()
        assert 'validation/'+row['stderr'] in z.namelist()
    for key in ('compilations','original_rust_tests','qemu_runs'):
        assert commands[key]==scope[key]==0
    for name in ('atlas.json','luna/inventory.json','luna/inventory.md','preparation-notes.md'):
        assert name in z.namelist()
assert len(scope['clauses'])==33
assert [r['id'] for r in scope['clauses']]==[f'MC{i:02d}' for i in range(1,34)]
assert len({r['slice'] for r in scope['clauses']})==33
assert scope['new_findings']==scope['new_repair_proposals']==0
assert not scope['product_files_modified'] and scope['whole_os_goal_remains_active']
for path,row in pub['owned_documents'].items():
    data=(ROOT/path).read_bytes()
    assert sha(data)==row['sha256'],path
    report_rows=[]
    for line in data.decode().splitlines():
        match=re.match(r'\| (MC\d\d) / (A\d|B\d|BP\d|C\d|D\d|E\d|F\d|G\d) \| (.+) \| (.+) \|$',line)
        if match: report_rows.append(dict(zip(['id','slice','contract','judgment'],match.groups())))
    assert report_rows==scope['clauses']
assert len(pub['navigation'])==2 and not pub['implementation_files_modified']
current={}
if args.current:
    drift=[]; source_drift=[]
    for row in index['inputs']:
        path=ROOT/row['path']
        data=path.read_bytes() if path.is_file() else b''
        if row['path'] in pub['navigation']:
            for entry in pub['navigation'][row['path']]['insertions']:
                insertion=entry['text'].encode()
                assert data.count(insertion)==1
                data=data.replace(insertion,b'',1)
        if sha(data)!=row['sha256']:
            drift.append(row['path'])
            if row['kind']=='source': source_drift.append(row['path'])
    presence_drift=[r['path'] for r in index['planned_path_presence']
                    if (ROOT/r['path']).exists()!=r['exists']]
    inventory_drift=[]
    for directory,paths in index['file_inventory'].items():
        actual=sorted(str(p.relative_to(ROOT)) for p in (ROOT/directory).rglob('*') if p.is_file())
        if actual!=paths: inventory_drift.append(directory)
    current={'input_drift':drift,'source_drift':source_drift,
             'planned_path_presence_drift':presence_drift,'file_inventory_drift':inventory_drift,
             'limits':'Drift is reported, not relabelled as a rerun or product failure.'}
print(json.dumps({'frozen_evidence':'PASS','inputs':126,'source_inputs':24,'clauses':33,
                  'openspec_commands':9,'original_rust_tests':0,'qemu_runs':0,
                  'new_findings':0,'new_repair_proposals':0,'current':current},
                 ensure_ascii=False,indent=2))
