#!/usr/bin/env python3
"""Read-only archive checks; never launch a compiler or emulator."""
import argparse, hashlib, json, pathlib, re, zipfile

E=pathlib.Path(__file__).resolve().parent;ROOT=E.parents[5]
def sha(data):return hashlib.sha256(data).hexdigest()
def read(name):return json.loads((E/name).read_text())
def main():
 parser=argparse.ArgumentParser();parser.add_argument('--current',action='store_true');args=parser.parse_args()
 manifest=read('manifest.json');inputs=read('inputs.json');pub=read('publication.json');root=read('root-check.json')
 assert manifest['baseline_head']==inputs['head']==pub['baseline_head']==root['baseline_head']=='1c6fd8439fb6be66f5a3059d2d91c21f655231a0'
 assert set(manifest['members'])=={p.name for p in E.iterdir() if p.is_file() and p.name!='manifest.json'}
 for name,r in manifest['members'].items():
  data=(E/name).read_bytes();assert len(data)==r['bytes'] and sha(data)==r['sha256'],name
 assert inputs['input_count']==len(inputs['inputs'])==19
 drift={}
 with zipfile.ZipFile(E/'inputs.zip') as frozen:
  assert set(frozen.namelist())==set(inputs['inputs'])
  for path,r in inputs['inputs'].items():
   data=frozen.read(path);assert len(data)==r['bytes'] and sha(data)==r['sha256'],path
   if args.current:
    file=ROOT/path;current=file.read_bytes() if file.is_file() else None
    if current is not None and path in pub['navigation']:
     for ins in pub['navigation'][path]['insertions']:
      assert current.count(ins['text'].encode())==1,path
      current=current.replace(ins['text'].encode(),b'',1)
    if data!=current:drift[path]={'frozen_sha256':r['sha256'],'current_sha256':sha(current) if current else None}
  for slice_ in read('source-slices.json'):
   data=frozen.read(slice_['path']);lines=data.decode().splitlines();assert sha(data)==slice_['source_sha256']
   assert slice_['numbered_lines']==[f'{i}: {lines[i-1]}' for i in range(slice_['start'],slice_['end']+1)]
  original=frozen.read('crates/sos-kernel/src/formal_trap.S').decode()
  subs=read('substitutions.json');assert sha(original.encode())==subs['original_source_sha256']
  assert set(re.findall(r'\{(\w+)\}',original))==set(subs['values'])
  rendered=re.sub(r'\{(\w+)\}',lambda m:str(subs['values'][m[1]]),original).encode()
  assert sha(rendered)==subs['rendered_sha256']
 with zipfile.ZipFile(E/'execution.zip') as raw:
  assert raw.read('formal-trap-root/formal-trap-rendered.S')==rendered
  runs=read('runs.json');assert len(runs)==7 and all(r['returncode']==0 and not r['timed_out'] for r in runs)
  for r in runs:
   assert r['before']['scope_equal'] and r['after']['scope_equal']
   assert not r['before']['input_drift'] and not r['after']['input_drift']
   for stream in ['stdout','stderr']:assert sha(raw.read('formal-trap-root/'+r['id']+'.'+stream))==r[stream+'_sha256']
  qemu=[r for r in runs if r['id']=='qemu'];assert len(qemu)==1
  assert qemu[0]['kind']=='actual_original_assembly_S_U_fixture_not_OS'
  assert qemu[0]['argv'][qemu[0]['argv'].index('-bios')+1]=='none'
  assert raw.read('formal-trap-root/qemu.stdout').decode().strip()=='PASS original-asm S/U roundtrip: 31 saved GPRs; 31 restored GPRs; four reply slots; sepc+4; kernel-stack; CSR mask'
  for name,r in read('artifacts.json').items():
   data=raw.read('formal-trap-root/artifacts/'+name);assert len(data)==r['bytes'] and sha(data)==r['sha256'],name
  fixture=raw.read('formal-trap-root/fixture.S').decode()
  assert 'csrw satp, zero' in fixture and 'li a0, 0\n ret' in fixture
  assert fixture.count('.space 4096')==3 and 'restored_capture:' in fixture and 'check_saved:' in fixture and 'check_restored:' in fixture
  assert subs['storage_offsets_are_fixture_offsets_not_production_rust_offsets'] and subs['original_uaccess_checker_not_linked']
  assert subs['rust_authority_functions_are_explicit_assembly_stubs']
 assert read('luna-pre-publication.json')['overall']=='PASS' and not read('luna-pre-publication.json')['mechanical_anomalies']
 assert root['original_rust_tests_run']==root['new_confirmed_defects']==root['new_repair_proposals']==0 and not root['full_os_executed']
 assert root['prior_runtime_source_equal'] and root['prior_runtime_sha256']==inputs['inputs']['crates/sos-kernel/src/formal_runtime.rs']['sha256']
 with zipfile.ZipFile(E/'owned-documents.zip') as owned:
  assert set(owned.namelist())==set(pub['owned_documents']) and len(owned.namelist())==1
  for path,r in pub['owned_documents'].items():
   data=owned.read(path);assert len(data)==r['bytes'] and sha(data)==r['sha256']
   assert re.findall(r'^\| (FT\d+) \|',data.decode(),re.M)==root['clauses']==[f'FT{i:02d}' for i in range(1,21)]
   if args.current:assert (ROOT/path).read_bytes()==data,path
 validation=read('validation.json');assert validation['returncode']==0 and validation['argv']==['openspec','validate','poc-to-target-cutover','--strict']
 for stream in ['stdout','stderr']:assert sha((E/('openspec-strict.'+stream)).read_bytes())==validation[stream+'_sha256']
 cleanup=read('cleanup.json');assert cleanup['initially_absent'] and cleanup['removed'] and cleanup['only_owned_artifacts_removed']
 if args.current:
  assert not pathlib.Path(cleanup['path']).exists()
  scoped=sorted(set(drift)&set(root['current_review_scope']))
  print(json.dumps({'current_input_drift':drift,'current_review_scope_drift':scoped,'frozen_fixture_is_not_current_os_acceptance':True},ensure_ascii=False,indent=2))
  assert not scoped,'reviewed scope changed; frozen evidence remains independently verifiable'
 print('OK: 20 clauses; 19 frozen inputs; 7 commands; one original-assembly S/U QEMU fixture; zero current Rust tests or OS execution; strict validation; no new repair proposal')
if __name__=='__main__':main()
