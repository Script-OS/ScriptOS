import argparse,hashlib,json,pathlib,re,zipfile
P=pathlib.Path(__file__).resolve().parent
parser=argparse.ArgumentParser();parser.add_argument('--current',action='store_true');args=parser.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
manifest=json.loads((P/'manifest.json').read_text())
assert {p.name for p in P.iterdir() if p.is_file()}=={'manifest.json'}|{r['path'] for r in manifest['members']}
for r in manifest['members']:
    b=(P/r['path']).read_bytes();assert len(b)==r['bytes'] and sha(b)==r['sha256'],r['path']
idx=json.loads((P/'input-index.json').read_text());scope=json.loads((P/'scope.json').read_text());pub=json.loads((P/'publication.json').read_text())
with zipfile.ZipFile(P/'inputs.zip') as z:
    assert z.testzip() is None and sorted(z.namelist())==sorted(r['path'] for r in idx['inputs'])
    for r in idx['inputs']:
        b=z.read(r['path']);assert len(b)==r['bytes'] and sha(b)==r['sha256'],r['path']
with zipfile.ZipFile(P/'checks.zip') as z:
    assert z.testzip() is None
    log=json.loads(z.read('commands.json'));assert len(log['commands'])==8 and all(r['rc']==0 and not r['before_drift'] and not r['after_drift'] for r in log['commands'])
    for r in log['commands']:
        stdout=z.read('validation/'+r['stdout']).decode();z.read('validation/'+r['stderr'])
        if 'test_counts' in r:
            m=re.search(r'test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out;',stdout);assert m
            assert dict(zip(['passed','failed','ignored','measured','filtered'],map(int,m.groups())))==r['test_counts']
    assert [r['guarded_input_count'] for r in log['commands'][:5]]==[75]*5
    assert [r['guarded_input_count'] for r in log['commands'][5:]]==[76]*3
    assert log['commands'][5]['test_counts']==scope['final_original_counts']
    assert log['commands'][6]['test_counts']==scope['final_observation_counts']
    for n,h in log['adapters'].items():assert sha(z.read(n))==h,n
    for n,r in scope['artifacts'].items():
        b=z.read(n);assert len(b)==r['bytes'] and sha(b)==r['sha256'],n
    for r in scope['supplemental_inventory_inputs']:assert sha(z.read('supplemental-inputs/'+r['path']))==r['sha256']
assert len(idx['inputs'])==76 and sum(r['kind']=='source' for r in idx['inputs'])==66
assert [r['id'] for r in scope['clauses']]==[f'FL{i:02d}' for i in range(1,19)]
assert scope['new_findings']==0 and scope['new_repair_proposals']==[]
assert scope['final_original_counts']['passed']==20 and scope['final_observation_counts']['passed']==4
assert not scope['implementation_files_modified'] and not scope['rv64_or_qemu_or_hardware_executed']
drift=[]
if args.current:
    root=next(p for p in P.parents if (p/'Cargo.toml').is_file() and (p/'openspec').is_dir())
    for r in idx['inputs']+scope['supplemental_inventory_inputs']:
        path=root/r['path'];b=path.read_bytes() if path.is_file() else b''
        if r['path'] in pub['navigation']:
            for ins in pub['navigation'][r['path']]['insertions']:b=b.replace(ins['text'].encode(),b'',1)
        if sha(b)!=r['sha256']:drift.append(r['path'])
    for path,r in pub['owned_documents'].items():
        b=(root/path).read_bytes();assert len(b)==r['bytes'] and sha(b)==r['sha256'],path
    for path,row in pub['navigation'].items():assert sha((root/path).read_bytes())==row['working_after_sha256'],path
print(json.dumps({'verified':True,'clauses':18,'original_tests_unique':20,'audit_observations_unique':4,'new_findings':0,'current_input_drift':drift,'limits':'Archive verification never executes code or binary members. Current drift is reported separately from immutable evidence validity.'},ensure_ascii=False))
