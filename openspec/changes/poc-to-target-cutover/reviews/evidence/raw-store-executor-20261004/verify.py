import argparse,hashlib,json,pathlib,re,zipfile
P=pathlib.Path(__file__).resolve().parent
parser=argparse.ArgumentParser();parser.add_argument('--current',action='store_true');args=parser.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
manifest=json.loads((P/'manifest.json').read_text())
assert {p.name for p in P.iterdir() if p.is_file()}=={'manifest.json'}|{r['path'] for r in manifest['members']}
for r in manifest['members']:
    b=(P/r['path']).read_bytes();assert len(b)==r['bytes'] and sha(b)==r['sha256'],r['path']
idx=json.loads((P/'input-index.json').read_text());scope=json.loads((P/'scope.json').read_text());pub=json.loads((P/'publication.json').read_text())
assert len(idx['inputs'])==94 and sum(r['kind']=='source' for r in idx['inputs'])==79
assert [r['id'] for r in scope['clauses']]==[f'RE{i:02d}' for i in range(1,21)]
assert scope['new_findings']==1 and scope['new_repair_proposals']==['block-unavailable-effect-contract-reconciliation']
assert not scope['implementation_files_modified'] and not scope['rv64_or_qemu_executed']
assert not scope['post_io_effectful_unavailable_reachability_proved']
with zipfile.ZipFile(P/'inputs.zip') as inputs,zipfile.ZipFile(P/'checks.zip') as z:
    assert inputs.testzip() is None and z.testzip() is None
    assert len(z.namelist())==len(set(z.namelist()))
    assert sorted(inputs.namelist())==sorted(r['path'] for r in idx['inputs'])
    for r in idx['inputs']:
        b=inputs.read(r['path']);assert len(b)==r['bytes'] and sha(b)==r['sha256'],r['path']
    log=json.loads(z.read('commands.json'))
    assert len(log['commands'])==9 and all(r['rc']==0 and not r['before_drift'] and not r['after_drift'] for r in log['commands'])
    assert [r['guarded_input_count'] for r in log['commands']]==[93]*4+[94]*5
    for r in log['commands']:
        stdout=z.read('validation/'+r['stdout']).decode();z.read('validation/'+r['stderr'])
        if 'test_counts' in r:
            m=re.search(r'test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out;',stdout);assert m
            assert dict(zip(['passed','failed','ignored','measured','filtered'],map(int,m.groups())))==r['test_counts']
            assert r['test_counts']=={'passed':7,'failed':0,'ignored':0,'measured':0,'filtered':6}
    assert log['commands'][4]['test_counts']==scope['final_observation_counts']
    for key in ['adapters','final_adapters']:
        for n,h in log[key].items():assert sha(z.read(n))==h,n
    excerpts=json.loads(z.read('excerpts.json'));assert len(excerpts)==9
    fixture=z.read('executor_fixture.rs')
    for r in excerpts:
        body=b''.join(inputs.read(r['source']).splitlines(keepends=True)[r['start_line']-1:r['end_line']])
        assert sha(body)==r['sha256'] and len(body)==r['bytes'],r['marker']
        assert fixture.count(body)==1,r['marker']
    dependency=json.loads(z.read('dependency-closure.json'))
    assert dependency['local_compiler_dependency_count']==57
    assert set(dependency['local_compiler_dependencies'])<={r['path'] for r in idx['inputs']}
    for n,r in scope['artifacts'].items():
        b=z.read(n);assert len(b)==r['bytes'] and sha(b)==r['sha256'],n
    for r in scope['supplemental_inventory_inputs']:
        b=z.read('supplemental-inputs/'+r['path']);assert len(b)==r['bytes'] and sha(b)==r['sha256'],r['path']
    for path,r in pub['owned_documents'].items():
        b=z.read('owned-documents/'+path);assert len(b)==r['bytes'] and sha(b)==r['sha256'],path
    assert z.read('owned-documents/openspec/changes/block-unavailable-effect-contract-reconciliation/tasks.md').count(b'- [ ]')==3
    supplement=json.loads(z.read('status-supplement.json'))
    assert supplement['checked']==4 and supplement['unchecked']==0 and not supplement['test_inputs_or_test_counts_changed']
    assert scope['status_navigation_changes_total']==6
    for path,row in pub['navigation'].items():
        before=z.read('navigation-before/'+path);assert sha(before)==row['working_before_sha256']
        after=before
        for rep in row['replacements']:
            assert after.count(rep['old'].encode())==1;after=after.replace(rep['old'].encode(),rep['new'].encode(),1)
        for ins in row['insertions']:
            anchor=ins['anchor'].encode();assert after.count(anchor)==1
            at=after.index(anchor)+(len(anchor) if ins['after'] else 0);after=after[:at]+ins['text'].encode()+after[at:]
        assert sha(after)==row['working_after_sha256'],path
    cases={}
    for folder in ['cases','cases-preliminary']:
        names=sorted(n for n in z.namelist() if n.startswith(folder+'/') and n.endswith('.json'));assert len(names)==25
        rows=[json.loads(z.read(n)) for n in names];assert len({r['case'] for r in rows})==25
        assert {v:sum(r['verdict']==v for r in rows) for v in ['Durable','Provider','Fatal']}=={'Durable':2,'Provider':2,'Fatal':21}
        for r in rows:
            assert r['old_generation']==2 and r['write_set_pages']==2
            assert all(e['deadline_ticks']==123456 and e['clock_epoch']==7 for e in r['events'])
            if r['verdict']=='Fatal':assert r['mounted_generation'] is None and r['owner_events']==[]
            if r['verdict']=='Provider':assert r['owner_events']==['recover'] and r['mounted_generation']==2
            if r['verdict']=='Durable':assert r['owner_events']==['promote'] and r['mounted_generation']==3
        cases[folder]={r['case']:r for r in rows}
    assert cases['cases']==cases['cases-preliminary']
drift=[]
if args.current:
    root=next(p for p in P.parents if (p/'Cargo.toml').is_file() and (p/'openspec').is_dir())
    for r in idx['inputs']+scope['supplemental_inventory_inputs']:
        path=root/r['path'];b=path.read_bytes() if path.is_file() else b''
        if r['path'] in pub['navigation']:
            row=pub['navigation'][r['path']]
            for ins in reversed(row['insertions']):b=b.replace(ins['text'].encode(),b'',1)
            for rep in reversed(row['replacements']):b=b.replace(rep['new'].encode(),rep['old'].encode(),1)
        if sha(b)!=r['sha256']:drift.append(r['path'])
    for path,r in pub['owned_documents'].items():
        b=(root/path).read_bytes() if (root/path).is_file() else b''
        if len(b)!=r['bytes'] or sha(b)!=r['sha256']:drift.append(path)
    for path,row in pub['navigation'].items():
        if sha((root/path).read_bytes())!=row['working_after_sha256']:drift.append(path)
print(json.dumps({'verified':True,'clauses':20,'audit_observations_unique':7,'scripted_io_scenarios_unique':25,'new_findings':1,'current_input_drift':sorted(set(drift)),'limits':'Only archive bytes are read; no archived script or test program is executed. Hardware/IPC/reachability are not verified.'},ensure_ascii=False))
