#!/usr/bin/env python3
"""Verify archived evidence without executing its code or binary."""
import argparse,hashlib,json,pathlib,re,zipfile
HERE=pathlib.Path(__file__).resolve().parent;ROOT=HERE.parents[5]
parser=argparse.ArgumentParser();parser.add_argument('--current',action='store_true');args=parser.parse_args()
def sha(data):return hashlib.sha256(data).hexdigest()
def read(n):return json.loads((HERE/n).read_text())
manifest=read('manifest.json')
assert {p.name for p in HERE.iterdir() if p.is_file()}=={r['path'] for r in manifest['members']}|{'manifest.json'}
for row in manifest['members']:
 data=(HERE/row['path']).read_bytes();assert len(data)==row['bytes'] and sha(data)==row['sha256'],row['path']
index=read('input-index.json');scope=read('scope.json');pub=read('publication.json')
assert len(index['inputs'])==29 and sum(r['kind']=='source' for r in index['inputs'])==16
assert all(r['equals_head'] for r in index['inputs'] if r['kind']=='source')
assert sum(not r['tracked'] for r in index['inputs'])==4
assert sum(r['tracked'] and not r['equals_head'] for r in index['inputs'])==3
with zipfile.ZipFile(HERE/'inputs.zip') as z:
 assert len(z.namelist())==len(set(z.namelist()))==29
 assert set(z.namelist())=={r['path'] for r in index['inputs']}
 for row in index['inputs']:
  data=z.read(row['path']);assert len(data)==row['bytes'] and sha(data)==row['sha256'],row['path']
 tasks=z.read('openspec/changes/legacy-gstage-root-table-separation/tasks.md').decode()
 assert len(re.findall(r'^- \[ \]',tasks,re.M))==5 and not re.search(r'^- \[[xX]\]',tasks,re.M)
 context=z.read('crates/hivebase/src/context.rs').decode()
 original_mmu=z.read('crates/hivebase/src/mmu.rs').decode()
 assert 'pub unsafe fn build_mmio_map' in original_mmu and '#[test]' not in original_mmu
with zipfile.ZipFile(HERE/'checks.zip') as z:
 assert len(z.namelist())==len(set(z.namelist())) and z.testzip() is None
 assert not any(n.endswith('.der') for n in z.namelist())
 for n,row in scope['artifacts'].items():
  data=z.read(n);assert len(data)==row['bytes'] and sha(data)==row['sha256'],n
 adapter=z.read('observe.rs').decode()
 assert sha(adapter.encode())==index['observer_sha256']
 assert ('#[path = "'+str(ROOT/'crates/hivebase/src/mmu.rs')+'"]').encode() in adapter.encode()
 assert len(index['adapter_constants'])==14
 for row in index['adapter_constants']:
  expected=int(row['value'].replace('_',''),16)
  for source in [context,adapter]:
   match=re.search(r'pub const '+row['name']+r': usize = (0x[0-9a-fA-F_]+);',source)
   assert match and int(match.group(1).replace('_',''),16)==expected,row['name']
 commands=json.loads(z.read('commands.json'));rows=commands['commands']
 assert len(rows)==scope['command_count']==8
 for row in rows:
  assert row['rc']==0 and row['before_drift']==row['after_drift']==[]
  assert row['observer_sha256']==index['observer_sha256']
  assert 'validation/'+row['stdout'] in z.namelist() and 'validation/'+row['stderr'] in z.namelist()
 assert rows[0]['argv'][1:]==['-vV'] and '--test' in rows[1]['argv']
 names=['a_fixture_mmio_addition_creates_cross_root_aliases','b_fixture_preserves_offset_while_creating_low_aliases',
  'removing_ram_leaf_also_removes_its_alias','rebuilding_root_clears_old_mmio_and_aliases']
 for row,name in zip(rows[2:6],names):
  assert row['argv'][1:]==[name,'--exact','--test-threads=1','--nocapture']
  assert row['test_counts']=={'passed':1,'failed':0,'ignored':0,'measured':0,'filtered':3}
  assert 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3 filtered out;' in z.read('validation/'+row['stdout']).decode()
 a=z.read('validation/'+rows[2]['stdout']).decode();b=z.read('validation/'+rows[3]['stdout']).decode()
 assert 'OBS A gpa=0x5000123 hpa=0x85000123 flags=0xdf' in a
 assert 'OBS A gpa=0x90000000 hpa=0x10000000 flags=0xd7' in a
 assert 'OBS B gpa=0x5000000 hpa=0x87000000 flags=0xdf' in b
 assert 'OBS B gpa=0xa000000 hpa=0x8c000000 flags=0xd7' in b
 for row,change in zip(rows[6:],['legacy-gstage-root-table-separation','poc-to-target-cutover']):
  assert row['argv'][1:]==['validate',change,'--strict']
 for key,expected in [('compilations',1),('new_observations',4),('original_module_tests',0),('cargo_runs',0),('qemu_runs',0)]:
  assert commands[key]==scope[key]==expected
 inventory=json.loads(z.read('luna/inventory.json'))
 assert inventory['head_stable'] and inventory['source_hashes_stable'] and len(inventory['mmu_definitions'])==30
 input_rows={r['path']:r for r in index['inputs']}
 for path,row in inventory['source_hashes_before'].items():
  assert row==inventory['source_hashes_after'][path] and row['sha256']==input_rows[path]['sha256']
 reference=json.loads(z.read('architecture-source.json'))
 assert reference['primary_source'] and reference['url']=='https://docs.riscv.org/reference/isa/v20260120/priv/hypervisor.html'
 assert all(n in z.namelist() for n in ['observe.d','atlas.json','luna/inventory.md'])
assert [r['id'] for r in scope['clauses']]==[f'LG{i:02d}' for i in range(1,17)]
assert scope['new_findings']==1 and scope['new_repair_proposals']==['legacy-gstage-root-table-separation']
assert scope['strict_commands']==2 and scope['unchecked_repair_tasks']==5
assert scope['host_pte_bytes'] and not scope['full_hivebase_crate_compiled'] and not scope['hardware_execution']
assert not scope['product_files_modified'] and not scope['original_tasks_specs_architecture_modified'] and scope['whole_os_goal_remains_active']
assert len(pub['owned_documents'])==5 and len(pub['navigation'])==2
assert not pub['implementation_files_modified'] and not pub['original_tasks_specs_architecture_modified']
for path,row in pub['owned_documents'].items():
 data=(ROOT/path).read_bytes();assert len(data)==row['bytes'] and sha(data)==row['sha256'],path
 if path.endswith('20261004-legacy-gstage-topology.md'):
  clauses=[]
  for line in data.decode().splitlines():
   match=re.match(r'\| (LG\d\d) \| (.+) \| (.+) \|$',line)
   if match:clauses.append(dict(zip(['id','contract','judgment'],match.groups())))
  assert clauses==scope['clauses']
current={}
if args.current:
 drift=[];source_drift=[]
 for row in index['inputs']:
  p=ROOT/row['path'];data=p.read_bytes() if p.is_file() else b''
  if row['path'] in pub['navigation']:
   for insertion in pub['navigation'][row['path']]['insertions']:
    exact=insertion['text'].encode();assert data.count(exact)==1;data=data.replace(exact,b'',1)
  if sha(data)!=row['sha256']:
   drift.append(row['path'])
   if row['kind']=='source':source_drift.append(row['path'])
 current={'input_drift':drift,'source_drift':source_drift,'limits':'Byte comparison only; no new tests/boot evidence.'}
print(json.dumps({'frozen_evidence':'PASS','inputs':29,'source_inputs':16,'clauses':16,
 'host_observations':4,'strict_commands':2,'original_module_tests':0,'qemu_runs':0,
 'new_findings':1,'unchecked_repair_tasks':5,'current':current},ensure_ascii=False,indent=2))
