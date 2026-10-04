#!/usr/bin/env python3
"""Read-only evidence verification. Never builds or runs product tests."""
import hashlib,json,pathlib,re,shlex,sys,zipfile
E=pathlib.Path(__file__).resolve().parent;ROOT=E.parents[5]
def sha(b):return hashlib.sha256(b).hexdigest()
def j(z,n):return json.loads(z.read(n))
def observed(s):
 out=[]
 for block in re.split(r'(?=^test \S+ \.\.\.)|(?=^test result:)',s,flags=re.M):
  m=re.match(r'^test (\S+) \.\.\. ',block)
  if m:assert block.strip().endswith('ok'),block;out.append(m.group(1))
 return sorted(out)
m=json.loads((E/'manifest.json').read_text())
for n,r in m['files'].items():
 b=(E/n).read_bytes();assert len(b)==r['bytes'] and sha(b)==r['sha256'],n
pub=json.loads((E/'publication.json').read_text())
with zipfile.ZipFile(E/'inputs.zip') as z,zipfile.ZipFile(E/'checks.zip') as c:
 idx=j(c,'input-index.json');rows=idx['inputs'];known={r['path']:r for r in rows}
 assert len(rows)==len(known)==317 and set(z.namelist())==set(known) and len(z.namelist())==317
 assert sum(r['source_or_build_input'] for r in rows)==300 and len(idx['reachable_path_crate_manifests'])==10
 assert all(r['equals_head'] for r in rows if r['source_or_build_input'])
 for r in rows:
  b=z.read(r['path']);assert len(b)==r['bytes'] and sha(b)==r['sha256'],r['path']
 commands=j(c,'commands.json');assert len(commands)==10
 for r in commands:
  assert r['rc']==0 and not r['before_drift'] and not r['after_drift'] and r['head_before']==r['head_after']==idx['head'],r['name']
  for suffix in ['.stdout','.stderr']:assert r['name']+suffix in c.namelist()
 overrides=j(c,'owned-proposal-overrides.json');assert len(overrides)==3
 for p,r in overrides.items():
  assert r['frozen_sha256']==known[p]['sha256'] and known[p]['equals_head']
  assert pub['owned_documents'][p]['sha256']==r['owned_after_sha256'] and pub['owned_documents'][p]['frozen_before_sha256']==r['frozen_sha256']
 census=j(c,'test-census.json');executed=[]
 binaries=j(c,'test-binaries.json');assert len(binaries)==2
 for r,binary in zip(commands[2:4],binaries):
  assert '--no-run' in r['argv'] and '--locked' in r['argv'] and '--offline' in r['argv']
  artifacts=[json.loads(s) for s in c.read(r['name']+'.stdout').decode().splitlines() if s.startswith('{')]
  exact=[x for x in artifacts if x.get('reason')=='compiler-artifact' and x.get('executable')==binary['path'] and x.get('profile',{}).get('test') and x.get('target',{}).get('name')==binary['name']]
  assert len(exact)==1
 for r,mod,count in zip(commands[4:7],['prepare','preparation','raw'],[6,10,20]):
  expected=sorted(f'assembler_{mod}::tests::{n}' for n in re.findall(r'#\[test\]\s*fn (\w+)',z.read(f'crates/system-services/src/assembler_{mod}_tests.rs').decode()))
  assert len(expected)==count and r['argv']==[binaries[0]['path'],f'assembler_{mod}::tests::','--test-threads=1','--nocapture']
  s=c.read(r['name']+'.stdout').decode();assert observed(s)==expected and f'test result: ok. {count} passed; 0 failed; 0 ignored;' in s;executed+=expected
 r=commands[7];assert r['argv']==[binaries[1]['path'],'--test-threads=1','--nocapture']
 expected=sorted(re.findall(r'#\[test\]\s*fn (\w+)',z.read('crates/packaging/tests/bootstrap_preparation_durable.rs').decode()))
 s=c.read(r['name']+'.stdout').decode();assert observed(s)==expected and len(expected)==3 and 'test result: ok. 3 passed; 0 failed; 0 ignored;' in s;executed+=expected
 assert 'domain 4: 17 Write/Flush events, 36 crash observations (old=33, new=3)' in s
 assert len(executed)==len(set(executed))==39 and executed==census['executed']==census['selected_tests'] and census['unique_original_tests']==39 and census['durable_write_flush_events']==17 and census['durable_crash_observations']==36
 recovery=j(c,'driver-recovery.json');assert recovery['initial_driver_rc']==1 and recovery['product_command_failures']==0 and recovery['recovered_original_tests']==39 and recovery['initial_stdout_excerpt']==s
 for r,change in zip(commands[8:],['phase-current-evidence-reconciliation','poc-to-target-cutover']):
  assert r['argv'][1:]==['validate',change,'--strict'] and change in c.read(r['name']+'.stdout').decode()
 with zipfile.ZipFile(E/'test-artifacts.zip') as a:
  assert set(a.namelist())=={r['archive_member'] for r in binaries} and len(a.namelist())==2
  for r in binaries:
   b=a.read(r['archive_member']);assert r['archived'] and len(b)==r['bytes'] and sha(b)==r['sha256']
  assert binaries[0]['bytes']==8187200 and binaries[1]['bytes']==2552800
 deps=j(c,'compiled-local-inputs.json');assert deps['depfiles']==53 and len(deps['local_dependency_paths'])==164 and not deps['missing'] and set(deps['local_dependency_paths'])<=set(known)
 local=set();cache=pathlib.Path(json.loads((E/'cleanup.json').read_text())['path'])
 with zipfile.ZipFile(E/'dependency-files.zip') as a:
  assert len(a.namelist())==len(set(a.namelist()))==53
  for n in a.namelist():
   for token in shlex.split(a.read(n).decode().replace('\\\n',' ')):
    q=pathlib.Path(token.rstrip(':'))
    if not q.is_absolute():q=ROOT/q
    q=q.resolve()
    if q.is_relative_to(ROOT) and not q.is_relative_to(cache):
     p=q.relative_to(ROOT).as_posix()
     if p in known or (ROOT/p).is_file():local.add(p)
 assert sorted(local)==deps['local_dependency_paths']
 witnesses=j(c,'physical-witness.json');assert len(witnesses)==16
 for r in witnesses:assert z.read(r['path']).decode().splitlines()[r['line']-1].strip()==r['text'],r
 luna=j(c,'luna-inventory.json');comparison=j(c,'luna-comparison.json');assert len(luna['read_hashes'])==comparison['count']==19 and comparison['all_match']
 assert sum(r['in_frozen_inputs'] for r in comparison['inputs'])==18
 for r in comparison['inputs']:
  orig=luna['read_hashes'][r['path']];b=z.read(r['path']) if r['in_frozen_inputs'] else c.read(r['checks_member'])
  assert sha(b)==r['sha256']==orig['sha256']==orig['after_sha256'] and len(b)==orig['bytes'] and orig['unchanged']
 results=j(c,'results.json');assert results=={'baseline_head':idx['head'],'inputs':317,'source_inputs':300,'contract_inputs':17,'path_crates':10,'review_items':[f'AR{i:02}' for i in range(1,16)],'commands':10,'strict_passes':2,'original_tests':39,'new_confirmed_findings':1,'new_proposals':0,'existing_proposals_expanded':1,'product_implementation_changes':False,'rust_host_test_builds':2,'rv64_builds':0,'qemu_runs':0,'source_drift':[]}
 assert pub['baseline_head']==idx['head'] and len(pub['owned_documents'])==4 and len(pub['navigation'])==2
 for p,r in pub['owned_documents'].items():assert sha((ROOT/p).read_bytes())==r['sha256'],p
 report=next(p for p,r in pub['owned_documents'].items() if r['kind']=='new_audit_report');text=(ROOT/report).read_text();assert re.findall(r'^\| (AR\d+) \|',text,re.M)==results['review_items']
 cleanup=json.loads((E/'cleanup.json').read_text());assert cleanup['removed_bytes']==123603089 and cleanup['test_binary_verified_in_archive_before_delete'] and cleanup['removed_only_phase_owned_cargo_cache'] and not cleanup['cache_exists_after'] and not pathlib.Path(cleanup['path']).exists()
 drift=[];superseded=[];navigation=[]
 if '--current' in sys.argv:
  for p,r in pub['navigation'].items():
   s=(ROOT/p).read_text();assert sha(s.encode())==r['working_after_sha256']
   for ins in r['insertions']:assert s.count(ins['text'])==1;s=s.replace(ins['text'],'',1)
   assert sha(s.encode())==r['working_before_sha256'];navigation.append(p)
  for p,r in known.items():
   b=(ROOT/p).read_bytes() if (ROOT/p).is_file() else b''
   if sha(b)==r['sha256']:continue
   if p in overrides:assert sha(b)==overrides[p]['owned_after_sha256'];superseded.append(p);continue
   if p in pub['navigation']:
    s=b.decode()
    for ins in pub['navigation'][p]['insertions']:s=s.replace(ins['text'],'',1)
    assert sha(s.encode())==r['sha256'];continue
   drift.append(p)
  assert not drift and len(superseded)==3,drift
 if (E/'publication-check.zip').exists():
  with zipfile.ZipFile(E/'publication-check.zip') as a:
   assert len(a.namelist())==6;check=j(a,'publication-check.json');assert check['success'] and check['review_items']==15 and check['original_tests']==39 and check['inputs']==317 and check['commands']==10
 print(json.dumps({'success':True,'mode':'current' if '--current' in sys.argv else 'frozen','review_items':15,'original_tests':39,'inputs':317,'commands':10,'depfiles':53,'local_dependency_paths':164,'current_drift':drift,'owned_proposal_extensions':superseded,'exact_navigation':navigation}))
