#!/usr/bin/env python3
"""Check frozen evidence without executing ZIP code, compiler or QEMU."""
import argparse,hashlib,json,pathlib,re,zipfile
HERE=pathlib.Path(__file__).resolve().parent
ROOT=HERE.parents[5]
parser=argparse.ArgumentParser();parser.add_argument('--current',action='store_true')
args=parser.parse_args()
def sha(data):return hashlib.sha256(data).hexdigest()
def read(name):return json.loads((HERE/name).read_text())
manifest=read('manifest.json')
assert {p.name for p in HERE.iterdir() if p.is_file()}=={r['path'] for r in manifest['members']}|{'manifest.json'}
for row in manifest['members']:
 data=(HERE/row['path']).read_bytes()
 assert len(data)==row['bytes'] and sha(data)==row['sha256'],row['path']
index=read('input-index.json');scope=read('scope.json');pub=read('publication.json')
assert len(index['inputs'])==162
assert sum(r['kind']=='source' for r in index['inputs'])==47
assert all(r['equals_head'] for r in index['inputs'] if r['kind']=='source')
assert sum(not r['tracked'] for r in index['inputs'])==65
assert sum(r['tracked'] and not r['equals_head'] for r in index['inputs'])==24
assert len(index['planned_path_presence'])==13 and not any(r['exists'] for r in index['planned_path_presence'])
with zipfile.ZipFile(HERE/'inputs.zip') as z:
 assert len(z.namelist())==len(set(z.namelist()))==162
 assert set(z.namelist())=={r['path'] for r in index['inputs']}
 for row in index['inputs']:
  data=z.read(row['path'])
  assert len(data)==row['bytes'] and sha(data)==row['sha256'],row['path']
 original=z.read('crates/boot/verify-normal.sh')
 tasks=z.read('openspec/changes/legacy-normal-harness-process-ownership/tasks.md').decode()
 assert len(re.findall(r'^- \[ \]',tasks,re.M))==5 and not re.search(r'^- \[[xX]\]',tasks,re.M)
with zipfile.ZipFile(HERE/'checks.zip') as z:
 assert len(z.namelist())==len(set(z.namelist())) and not z.testzip()
 assert not any(name.endswith('.der') for name in z.namelist())
 commands=json.loads(z.read('commands.json'))
 assert len(commands['commands'])==scope['strict_commands']==6
 for row in commands['commands']:
  assert row['rc']==0 and row['before_drift']==row['after_drift']==[]
  assert row['argv'][1:]==['validate',row['change'],'--strict']
  assert 'validation/'+row['stdout'] in z.namelist() and 'validation/'+row['stderr'] in z.namelist()
 obs=json.loads(z.read('observation.json'))
 assert obs['fixture_case_count']==scope['host_mock_observations']==2
 for case in obs['cases']:
  prefix='fixture-'+str(case['case'])+'/'
  assert z.read(prefix+'verify-normal.sh')==original
  assert case['exact_original_wrapper_sha256']==sha(original)
  assert case['rc']==case['mock_child_rc'] and case['rc'] in [0,17]
  assert case['before_drift']==case['after_drift']==[]
  assert case['real_qemu_runs']==case['real_signal_operations']==0
  selectors=[json.loads(line) for line in z.read(prefix+'signals.jsonl').decode().splitlines()]
  assert selectors==case['signal_argv']==[['-f','net_echo.py'],['-f','qemu-system-riscv64']]
  assert z.read(prefix+'stdin.txt').decode().splitlines()==case['stdin_commands']
  assert z.read(prefix+'output.out')==b'MOCK_RUN_ARG=interactive\n'
 for key in ['compilations','original_rust_tests','qemu_runs']:
  assert commands[key]==obs[key]==scope[key]==0
 assert obs['real_signal_operations']==scope['real_signal_operations']==0
 resource=json.loads(z.read('luna/resource-current-facts.json'))
 assert resource['head_stable'] and resource['inputs_stable'] and len(resource['inputs'])==19
 for path,row in resource['inputs'].items():
  data=z.read('luna/source-bytes/'+path)
  assert len(data)==row['bytes'] and sha(data)==row['sha256'],path
 assert all(name in z.namelist() for name in ['atlas.json','luna/inventory.json','luna/inventory.md','preparation-notes.md'])
assert len(scope['clauses'])==13 and [r['id'] for r in scope['clauses']]==[f'MC{i:02d}' for i in range(34,47)]
assert [r['slice'] for r in scope['clauses']]==['H1','H2','H3','H4','I1','I2','I3','J1','J2','J3','K1','K2','K3']
assert scope['new_findings']==1 and scope['new_repair_proposals']==['legacy-normal-harness-process-ownership']
assert not scope['product_files_modified'] and not scope['original_tasks_specs_architecture_modified']
assert scope['whole_os_goal_remains_active'] and scope['unchecked_repair_tasks']==5
assert len(pub['owned_documents'])==5 and len(pub['navigation'])==2
assert not pub['implementation_files_modified'] and not pub['original_tasks_specs_architecture_modified']
for path,row in pub['owned_documents'].items():
 data=(ROOT/path).read_bytes();assert sha(data)==row['sha256'] and len(data)==row['bytes'],path
 if path.endswith('20261004-m1-persistence-cutover.md'):
  rows=[]
  for line in data.decode().splitlines():
   match=re.match(r'\| (MC\d\d) / ([HIJK]\d) \| (.+) \| (.+) \|$',line)
   if match:rows.append(dict(zip(['id','slice','contract','judgment'],match.groups())))
  assert rows==scope['clauses']
current={}
if args.current:
 drift=[];source_drift=[]
 for row in index['inputs']:
  p=ROOT/row['path'];data=p.read_bytes() if p.is_file() else b''
  if row['path'] in pub['navigation']:
   for insertion in pub['navigation'][row['path']]['insertions']:
    exact=insertion['text'].encode();assert data.count(exact)==1
    data=data.replace(exact,b'',1)
  if sha(data)!=row['sha256']:
   drift.append(row['path'])
   if row['kind']=='source':source_drift.append(row['path'])
 resource_drift=[]
 for path,row in resource['inputs'].items():
  p=ROOT/path
  if not p.is_file() or sha(p.read_bytes())!=row['sha256']:resource_drift.append(path)
 current={'input_drift':drift,'source_drift':source_drift,'independent_resource_input_drift':resource_drift,
 'planned_path_presence_drift':[r['path'] for r in index['planned_path_presence'] if (ROOT/r['path']).exists()!=r['exists']],
 'limits':'Drift is reported; it does not constitute an OS rerun or product failure.'}
print(json.dumps({'frozen_evidence':'PASS','core_inputs':162,'source_inputs':47,'clauses':13,
 'strict_commands':6,'host_mock_observations':2,'qemu_runs':0,'real_signals':0,
 'new_findings':1,'unchecked_repair_tasks':5,'current':current},ensure_ascii=False,indent=2))
