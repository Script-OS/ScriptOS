#!/usr/bin/env python3
"""Read-only archive verification, without executing archived code or binaries."""
import argparse, datetime, hashlib, json, pathlib, re, zipfile
HERE=pathlib.Path(__file__).resolve().parent;ROOT=HERE.parents[5]
parser=argparse.ArgumentParser();parser.add_argument('--current',action='store_true');args=parser.parse_args()
def sha(data):return hashlib.sha256(data).hexdigest()
def read(n):return json.loads((HERE/n).read_text())
def task_counts(data):return [len(re.findall(r'^- \[ \]',data.decode(),re.M)),len(re.findall(r'^- \[[xX]\]',data.decode(),re.M))]
manifest=read('manifest.json')
assert len(manifest['members'])==6
assert {p.name for p in HERE.iterdir() if p.is_file()}=={r['path'] for r in manifest['members']}|{'manifest.json'}
for row in manifest['members']:
 data=(HERE/row['path']).read_bytes();assert len(data)==row['bytes'] and sha(data)==row['sha256'],row['path']
index=read('input-index.json');scope=read('scope.json');pub=read('publication.json')
assert len(index['inputs'])==33 and sum(r['kind']=='source' for r in index['inputs'])==9
assert all(r['equals_head'] for r in index['inputs'] if r['kind']=='source')
assert sum(not r['tracked'] for r in index['inputs'])==12 and sum(r['tracked'] and not r['equals_head'] for r in index['inputs'])==5
core={}
with zipfile.ZipFile(HERE/'inputs.zip') as z:
 assert len(z.namelist())==len(set(z.namelist()))==33 and z.testzip() is None
 assert set(z.namelist())=={r['path'] for r in index['inputs']}
 for row in index['inputs']:
  data=z.read(row['path']);assert len(data)==row['bytes'] and sha(data)==row['sha256'];core[row['path']]=data
assert task_counts(core['openspec/changes/legacy-assembler-request-borrow-lifetime/tasks.md'])==[4,0]
for change in ['c5-native-application-launch','c5-normal-workspace-runtime','c5-workspace-vfs-environment']:
 tasks=core['openspec/changes/'+change+'/tasks.md'];assert task_counts(tasks)==[0,3] and '设计交接'.encode() in tasks
changes=['legacy-assembler-replacement-effect-teardown','legacy-assembler-transitive-withdrawal']
with zipfile.ZipFile(HERE/'checks.zip') as z:
 assert len(z.namelist())==len(set(z.namelist())) and z.testzip() is None
 assert len(scope['artifacts'])==8
 for n,row in scope['artifacts'].items():
  data=z.read(n);assert len(data)==row['bytes'] and sha(data)==row['sha256'],n
 assert len(index['adapters'])==6
 for n,expected in index['adapters'].items():assert sha(z.read(n))==expected,n
 supplement=json.loads(z.read('supplemental-index.json'));assert len(supplement['inputs'])==8
 supplemental={}
 for row in supplement['inputs']:
  data=z.read('supplemental-inputs/'+row['path']);assert len(data)==row['bytes'] and sha(data)==row['sha256'];supplemental[row['path']]=data
 for c in changes:assert task_counts(supplemental['openspec/changes/'+c+'/tasks.md'])==[4,0]
 excerpts=json.loads(z.read('excerpts.json'));assert len(excerpts['records'])==20
 parts=[]
 for row in excerpts['records']:
  original=core[row['source']];assert sha(original)==row['source_sha256']
  part=b''.join(original.splitlines(keepends=True)[row['start_line']-1:row['end_line']])
  assert len(part)==row['bytes'] and sha(part)==row['sha256'],row['name'];parts.append(part)
 functions=[r for r in excerpts['records'] if r['kind']=='function'];assert len(functions)==8
 assert [r['name'] for r in functions]==['reconcile','re_attach','load_pkg','l_raise','remove_entry','provider_name_of','handle_register_asm','handle_dereg_asm']
 expected={'protocol_fixture.rs':b''.join(parts[:9]),
  'assembler_fixture.rs':parts[9]+parts[10]+b''.join(b'\n'+p for p in parts[11:17]),
  'registry_fixture.rs':parts[17]+b''.join(b'\n'+p for p in parts[18:])}
 for n,data in expected.items():assert z.read(n)==data and sha(data)==excerpts['generated'][n]
 observer=z.read('observe.rs').decode()
 assert 'const BLOCK_VA:OwnedBase=OwnedBase;' in observer and 'static BACKING:Backing' in observer
 assert all('include!("'+n+'");' in observer for n in expected)
 dependencies=set(re.findall(r'/[^\s]+\.rs',z.read('observe.d').decode()))
 assert len(dependencies)==4 and {pathlib.PurePosixPath(p).name for p in dependencies}==set(expected)|{'observe.rs'}
 assert not any('/crates/' in p for p in dependencies)
 commands=json.loads(z.read('commands.json'));rows=commands['commands'];assert len(rows)==11
 for i,row in enumerate(rows):
  assert row['rc']==0 and row['before_drift']==row['after_drift']==[] and row['adapter_sha256']==index['adapters']
  assert row['guarded_input_count']==(33 if i<8 else 41)
  if i>=8:assert row['supplemental_guarded_input_count']==8
  assert all('validation/'+row[n] in z.namelist() for n in ['stdout','stderr'])
 assert rows[0]['argv'][1:]==['-vV'] and 'rustc 1.98.1' in z.read('validation/'+rows[0]['stdout']).decode()
 assert '--test' in rows[1]['argv'] and '--emit' in rows[1]['argv']
 names=['changed_provider_set_leaves_old_registration','failed_replacement_leaves_old_registration','unchanged_provider_set_matches_cold',
  'transitive_removal_leaves_active_downstream','direct_removal_stops_immediate_dependent','leaf_removal_preserves_independent_entry']
 for row,name in zip(rows[2:8],names):
  assert row['argv'][1:]==[name,'--exact','--test-threads=1','--nocapture']
  assert row['test_counts']=={'passed':1,'failed':0,'ignored':0,'measured':0,'filtered':5}
  assert 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5 filtered out;' in z.read('validation/'+row['stdout']).decode()
 markers={2:'OBS replacement old_key_registered=true new_entry_active=true incremental_keys=2 cold_keys=1',
  3:'old_key_remains_after_removal=true unchanged_failure_not_retried=true cold_keys=0',
  5:'downstream_active=true downstream_binding_used=true target_unregistered=true incremental_keys=1 cold_keys=0'}
 for i,marker in markers.items():assert marker in z.read('validation/'+rows[i]['stdout']).decode()
 for row,c in zip(rows[8:],changes+['poc-to-target-cutover']):assert row['argv'][1:]==['validate',c,'--strict']
 stamp=datetime.datetime.fromisoformat
 assert stamp(index['utc'])<=stamp(rows[0]['utc_started'])
 assert stamp(rows[7]['utc_finished'])<=stamp(supplement['utc'])<=stamp(rows[8]['utc_started'])
 for key,value in [('compilations',1),('new_observations',6),('original_module_tests',0),('cargo_runs',0),('qemu_runs',0)]:assert commands[key]==scope[key]==value
 inventory=json.loads(z.read('luna/inventory.json'))
 assert inventory['head_stable'] and inventory['source_hashes_stable'] and inventory['head_before']==inventory['head_after']==index['head']
 assert len(inventory['source_hashes'])==5 and len(inventory['assembler_functions'])==7
 for path,row in inventory['source_hashes'].items():assert len(core[path])==row['bytes'] and sha(core[path])==row['sha256']
 for row in functions:
  if row['name'] in inventory['assembler_functions']:
   other=inventory['assembler_functions'][row['name']];assert row['start_line']==other['start_line'] and row['end_line']==other['end_line']
 assert all(n in z.namelist() for n in ['atlas.json','luna/inventory.md','freeze.py','run.py','supplement.py','package.py'])
assert [r['id'] for r in scope['clauses']]==[f'LR{i:02d}' for i in range(1,21)]
assert scope['new_findings']==scope['runtime_findings']==2 and scope['documentation_findings']==0
assert scope['new_repair_proposals']==changes and scope['unchecked_repair_tasks']==8 and scope['strict_commands']==3
assert scope['findings']==[{'change':c,'priority':'P2','unchecked_tasks':4} for c in changes]
assert scope['original_function_bodies']==8 and scope['exact_excerpt_records']==20 and scope['local_rust_dependencies']==4
for k in ['original_registry_handler_bodies','host_owned_backing_only','same_graph_cold_active_key_comparison','whole_os_goal_remains_active']:assert scope[k]
for k in ['source_modules_compiled_whole','original_fixed_f1_executed','normal_or_formal_launch_executed','hardware_execution',
 'actual_ipc_or_store_execution','process_stop_or_all_hart_drain_executed','product_files_modified','original_tasks_specs_architecture_modified']:assert not scope[k]
assert len(pub['owned_documents'])==9 and len(pub['navigation'])==2 and pub['baseline_head']==index['head']
assert not pub['implementation_files_modified'] and not pub['original_tasks_specs_architecture_modified']
for path,row in pub['owned_documents'].items():
 data=(ROOT/path).read_bytes();assert len(data)==row['bytes'] and sha(data)==row['sha256'],path
 if path.endswith('20261004-legacy-assembler-reconciliation.md'):
  clauses=[]
  for line in data.decode().splitlines():
   match=re.match(r'\| (LR\d\d) \| (.+) \| (.+) \|$',line)
   if match:clauses.append(dict(zip(['id','contract','judgment'],match.groups())))
  assert clauses==scope['clauses']
current={}
if args.current:
 drift=[];source_drift=[];supplemental_drift=[]
 for row in index['inputs']:
  p=ROOT/row['path'];data=p.read_bytes() if p.is_file() else b''
  if row['path'] in pub['navigation']:
   for ins in pub['navigation'][row['path']]['insertions']:
    own=ins['text'].encode();assert data.count(own)==1;data=data.replace(own,b'',1)
  if sha(data)!=row['sha256']:
   drift.append(row['path'])
   if row['kind']=='source':source_drift.append(row['path'])
 for row in supplement['inputs']:
  p=ROOT/row['path'];data=p.read_bytes() if p.is_file() else b''
  if sha(data)!=row['sha256']:supplemental_drift.append(row['path'])
 current={'core_input_drift':drift,'source_drift':source_drift,'supplemental_input_drift':supplemental_drift,'limits':'Byte comparison only; no new tests or boot evidence.'}
print(json.dumps({'frozen_evidence':'PASS','core_inputs':33,'source_inputs':9,'supplemental_inputs':8,'clauses':20,
 'original_function_bodies':8,'exact_excerpt_records':20,'host_observations':6,'strict_commands':3,
 'original_module_tests':0,'qemu_runs':0,'new_findings':2,'unchecked_repair_tasks':8,'current':current},ensure_ascii=False,indent=2))
