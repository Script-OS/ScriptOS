#!/usr/bin/env python3
"""Read-only audit evidence verification; never execute archived OS code."""
import argparse,hashlib,json,pathlib,re,zipfile
E=pathlib.Path(__file__).resolve().parent;ROOT=E.parents[5]
def sha(b):return hashlib.sha256(b).hexdigest()
p=argparse.ArgumentParser();p.add_argument('--current',action='store_true');opt=p.parse_args()
m=json.loads((E/'manifest.json').read_text());pub=json.loads((E/'publication.json').read_text())
for n,row in m['files'].items():
    b=(E/n).read_bytes();assert len(b)==row['bytes'] and sha(b)==row['sha256'],n
with zipfile.ZipFile(E/'checks.zip') as checks:
    assert len(checks.namelist())==len(set(checks.namelist()))
    idx=json.loads(checks.read('input-index.json'));pro=json.loads(checks.read('proposal-input-index.json'))
    assert idx['head']==m['baseline_head']==pub['baseline_head']
    assert idx['count']==len(idx['inputs'])==45 and idx['source_count']==16 and len(pro['inputs'])==4
    sources=[r for r in idx['inputs'] if r['source']];assert len(sources)==16
    assert [r['path'] for r in sources if not r['equals_head']]==['crates/sos-services/src/bin/service_net.rs']
    drift=[];own_drift=[]
    for arc,rows in [('inputs.zip',idx['inputs']),('proposal-inputs.zip',pro['inputs'])]:
        with zipfile.ZipFile(E/arc) as z:
            assert len(z.namelist())==len(rows) and set(z.namelist())=={r['path'] for r in rows}
            for row in rows:
                b=z.read(row['path']);assert len(b)==row['bytes'] and sha(b)==row['sha256'],row['path']
                if opt.current and (not (ROOT/row['path']).is_file() or sha((ROOT/row['path']).read_bytes())!=row['sha256']):
                    nav=pub['navigation'].get(row['path'])
                    if nav and row['sha256']==nav['working_before_sha256'] and sha((ROOT/row['path']).read_bytes())==nav['working_after_sha256']:own_drift.append(row['path'])
                    else:drift.append(row['path'])
    commands=json.loads(checks.read('commands.json'));assert len(commands)==6
    for row in commands:
        assert row['rc']==0 and not row['before_drift'] and not row['after_drift'] and row['guarded_inputs']==49
        assert row['argv'][1]=='validate' and row['argv'][-1]=='--strict'
        assert row['name']+'.stdout' in checks.namelist() and row['name']+'.stderr' in checks.namelist()
    witness=json.loads(checks.read('borrow-witness.json'))
    assert witness['shortest_chain_lines']==[374,406,539,625,1360,1361]
    assert not witness['invalid_reference_execution'] and witness['rust_builds']==witness['original_tests']==witness['qemu_runs']==0
    with zipfile.ZipFile(E/'inputs.zip') as z:
        b=z.read(witness['source']);assert sha(b)==witness['source_sha256'];lines=b.decode().splitlines()
        for fact in witness['physical_line_facts']:assert lines[fact['line']-1].strip()==fact['text']
        assert lines[405].strip()=='handle_launch(msg);' and lines[1359].strip()=='let reply = unsafe { &mut *RECV.0.get() };'
        fields=z.read('crates/shared/src/lib.rs').decode().splitlines()[356:361]
        assert fields==witness['message_fields'] and not any('UnsafeCell' in l for l in fields)
        luna=json.loads(checks.read('luna-inventory.json'));comp=json.loads(checks.read('luna-comparison.json'))
        assert len(luna['modules'])==13 and comp['all_match_root_frozen_inputs'] and comp['module_count']==13
        for mod in luna['modules']:
            b=z.read(mod['crate_path']);assert sha(b)==mod['source']['sha256'];ls=b.decode().splitlines()
            for call in mod['direct_ipc_recv_calls']:assert ls[call['line']-1].strip()==call['text']
        mods={r['crate_path'].split('/')[-1]:r for r in luna['modules']}
        assert mods['service_assembler.rs']['reply_wait_helpers'][0]['receive_slot']=='RECV'
        assert mods['service_store.rs']['reply_wait_helpers'][0]['receive_slot']=='REPLY'
        assert luna['requested_seams']['crates/sos-services/src/bin/service_assembler.rs'][0]['function']=='cascade_service_loop'
    results=json.loads(checks.read('results.json'))
    assert results['review_items']==[f'RP{i:02d}' for i in range(1,21)] and results['new_p2_findings']==1 and results['new_unimplemented_tasks']==4
    assert results['rust_builds']==results['original_tests']==results['qemu_runs']==0 and results['commands']==results['strict_passes']==6
    assert not results['invalid_reference_execution'] and not results['product_implementation_changes'] and not results['source_drift']
    with zipfile.ZipFile(E/'proposal-inputs.zip') as z:
        task=z.read('openspec/changes/legacy-assembler-request-borrow-lifetime/tasks.md').decode()
        assert len(re.findall(r'^- \[ \]',task,re.M))==4 and '- [x]' not in task
        assert 'skip_specs: true' in z.read('openspec/changes/legacy-assembler-request-borrow-lifetime/.openspec.yaml').decode()
if (E/'publication-check.zip').exists():
    with zipfile.ZipFile(E/'publication-check.zip') as z:
        assert len(z.namelist())==6 and len(set(z.namelist()))==6
        pc=json.loads(z.read('publication-check.json'))
        assert pc['report']['unique_contiguous_rp01_rp20'] and pc['report']['rp_count']==20
        assert pc['tasks']['count']==pc['tasks']['unchecked']==4 and len(pc['verifiers'])==2
        for row in pc['verifiers']:
            assert row['returncode']==0
            assert z.read(row['stdout_file']).decode().strip()==row['stdout']
            assert z.read(row['stderr_file']).decode().strip()==row['stderr']
assert len(pub['owned_documents'])==5
for path,row in pub['owned_documents'].items():assert sha((ROOT/path).read_bytes())==row['sha256'],path
for path,row in pub['navigation'].items():
    current=(ROOT/path).read_text()
    for item in row['insertions']:assert current.count(item['text'])==1,path
print(json.dumps({'archive_verified':True,'inputs':45,'proposal_inputs':4,'review_items':20,'new_confirmed_p2':1,'unimplemented_tasks':4,'strict_passes':6,'rust_builds':0,'original_tests':0,'qemu_runs':0,'current_input_drift_excluding_exact_own_navigation':drift if opt.current else 'not requested','exact_owned_navigation_changed_since_freeze':own_drift if opt.current else 'not requested'},ensure_ascii=False))
if opt.current:assert not drift,drift
