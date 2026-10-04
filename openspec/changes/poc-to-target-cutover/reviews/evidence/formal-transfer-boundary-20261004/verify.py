#!/usr/bin/env python3
"""Read-only evidence verification. Never execute archived OS code."""
import argparse,hashlib,json,pathlib,re,zipfile
E=pathlib.Path(__file__).resolve().parent;ROOT=E.parents[5]
def sha(b):return hashlib.sha256(b).hexdigest()
p=argparse.ArgumentParser();p.add_argument('--current',action='store_true');opt=p.parse_args()
m=json.loads((E/'manifest.json').read_text());pub=json.loads((E/'publication.json').read_text())
for n,r in m['files'].items():
 b=(E/n).read_bytes();assert len(b)==r['bytes'] and sha(b)==r['sha256'],n
with zipfile.ZipFile(E/'checks.zip') as c:
 assert len(c.namelist())==len(set(c.namelist()))
 idx=json.loads(c.read('input-index.json'));rows=idx['inputs'];assert len(rows)==338 and sum(r['source_or_build_input'] for r in rows)==320
 assert idx['head']==m['baseline_head']==pub['baseline_head'] and len(idx['reachable_path_crate_manifests'])==12
 assert [r['path'] for r in rows if r['source_or_build_input'] and not r['equals_head']]==['crates/sos-kernel/src/lifecycle.rs']
 assert len(idx['inventory_comparison'])==17 and all(idx['inventory_comparison'].values())
 drift=[];own=[]
 with zipfile.ZipFile(E/'inputs.zip') as z:
  assert len(z.namelist())==len(set(z.namelist()))==338 and set(z.namelist())=={r['path'] for r in rows}
  for r in rows:
   b=z.read(r['path']);assert len(b)==r['bytes'] and sha(b)==r['sha256'],r['path']
   if opt.current and (not (ROOT/r['path']).is_file() or sha((ROOT/r['path']).read_bytes())!=r['sha256']):
    nav=pub['navigation'].get(r['path'])
    if nav and (ROOT/r['path']).is_file() and r['sha256']==nav['working_before_sha256'] and sha((ROOT/r['path']).read_bytes())==nav['working_after_sha256']:own.append(r['path'])
    else:drift.append(r['path'])
  witness=json.loads(c.read('physical-witness.json'));assert len(witness)==26
  for r in witness:assert z.read(r['path']).decode().splitlines()[r['line']-1].strip()==r['text'],r
  luna=json.loads(c.read('luna-inventory.json'));comparison=json.loads(c.read('luna-comparison.json'))
  assert comparison['all_match'] and comparison['count']==17
  for group in ['requested_sources','supporting_sources_outside_requested_set','contract_sources']:
   for path,r in luna[group].items():assert sha(z.read(path))==r['sha256']
  supplement=json.loads(c.read('supplement-index.json'));assert len(supplement['inputs'])==40 and all(r['equals_head'] for r in supplement['inputs'])
  with zipfile.ZipFile(E/'supplemental-assets.zip') as a:
   assert len(a.namelist())==len(set(a.namelist()))==40 and set(a.namelist())=={r['path'] for r in supplement['inputs']}
   for row in supplement['inputs']:
    b=a.read(row['path']);assert len(b)==row['bytes'] and sha(b)==row['sha256']==row['head_blob_sha256']
    if opt.current and (not (ROOT/row['path']).is_file() or sha((ROOT/row['path']).read_bytes())!=row['sha256']):drift.append(row['path'])
  deps=json.loads(c.read('compiled-local-inputs.json'));assert deps['depfiles']==49 and len(deps['local_dependency_paths'])==166 and not deps['missing_from_original_plus_supplement']
  assert set(deps['local_dependency_paths']).issubset({r['path'] for r in rows+supplement['inputs']})
  with zipfile.ZipFile(E/'dependency-files.zip') as d:assert len(d.namelist())==len(set(d.namelist()))==49
  discovery=json.loads(c.read('expanded-build-discovery.json'));assert discovery['compiler_rc']==0 and discovery['audit_driver_rc']==1 and discovery['selected_tests_run']==0 and discovery['missing_after_39_asset_build']==['machines/qemu-virt-m1-c3.rs']
  expected=[
   'production_runtime::tests::formal_active_mm_deadline_reply_outer_snapshot_follows_move_cleanup',
   'production_runtime::tests::formal_active_mm_already_completed_reply_outer_snapshot_follows_move_cleanup',
   'ipc_core::tests::prepared_invoke_start_binds_distinct_snapshot_and_same_process_exact_identity',
   'ipc_core::tests::same_process_start_reserves_attachment_and_invocation_slots_before_enqueue',
   'production_runtime::tests::formal_ordinary_invocation_close_request_is_exact_meta_close_on_allowed_roots',
  ]
  for name in expected:
   mod,_,fn=name.split('::');text=z.read('crates/sos-kernel/src/'+mod+'.rs').decode()
   assert re.search(r'#\[test\]\s+fn '+re.escape(fn)+r'\(',text),name
 commands=json.loads(c.read('commands.json'));assert len(commands)==17
 for r in commands:
  assert r['rc']==0 and not r['before_drift'] and not r['after_drift'] and r['head_before']==idx['head']==r['head_after']
  assert r['name']+'.stdout' in c.namelist() and r['name']+'.stderr' in c.namelist()
 testrows=[r for r in commands if r['name'].endswith('-original-test')];assert len(testrows)==10
 executed=[]
 for r in testrows:
  assert r['argv'][2:]==['--exact','--test-threads=1']
  s=c.read(r['name']+'.stdout').decode();names=re.findall(r'^test (\S+) \.\.\. ok$',s,re.M)
  assert names==[r['argv'][1]] and 'test result: ok. 1 passed; 0 failed;' in s
  executed+=names
 assert executed==expected+expected and len(set(executed))==5
 census=json.loads(c.read('test-census.json'));assert census['executed']==census['selected_tests']==expected and census['unique_original_tests']==5 and census['expanded_inputs_executed']==expected and census['total_exact_executions']==10 and census['guarded_expanded_input_count']==378
 strict=[r for r in commands if '-strict-' in r['name']];assert len(strict)==2
 assert {r['argv'][2] for r in strict}=={'c5-native-application-launch','poc-to-target-cutover'} and all(r['argv'][1]=='validate' and r['argv'][-1]=='--strict' for r in strict)
 builds=[r for r in commands if 'build-original-host-tests' in r['name']];assert len(builds)==3
 assert {r['name'] for r in builds}=={'03-build-original-host-tests','11-build-original-host-tests-expanded-inputs','12-build-original-host-tests-final-inputs'}
 assert all('--no-run' in r['argv'] for r in builds)
 assert commands[10]['guarded_inputs']==377 and all(r['guarded_inputs']==378 for r in commands[11:])
 assert '--no-run' in builds[0]['argv'] and 'c4-memory-import' in builds[0]['argv'] and 'aarch64-apple-darwin' in builds[0]['argv']
 artifact=json.loads(c.read('test-binary.json'));assert artifact['archived'] and artifact['bytes']==42990720
 with zipfile.ZipFile(E/'test-artifacts.zip') as a:
  assert a.namelist()==[artifact['archive_member']];b=a.read(artifact['archive_member']);assert sha(b)==artifact['sha256'] and len(b)==artifact['bytes']
 results=json.loads(c.read('results.json'))
 assert results['rust_host_test_builds']==3 and results['original_test_executions']==10 and results['review_items']==[f'TB{i:02d}' for i in range(1,19)] and results['new_confirmed_findings']==results['new_proposals']==0
 assert results['inputs']==378 and results['initial_inputs']==338 and results['supplemental_assets']==40 and results['source_inputs']==320 and results['contract_inputs']==18 and results['original_tests']==5 and results['commands']==17 and results['strict_passes']==2
 assert not results['product_implementation_changes'] and not results['source_drift'] and not results['cross_table_observation_experiment'] and results['rv64_builds']==results['qemu_runs']==0
cleanup=json.loads((E/'cleanup.json').read_text());assert cleanup['removed_only_phase_owned_cargo_cache'] and cleanup['test_binary_verified_in_archive_before_delete'] and not cleanup['cache_exists_after'] and cleanup['total_removed_bytes']==386763180 and len(cleanup['runs'])==3
assert len(pub['owned_documents'])==1
for path,r in pub['owned_documents'].items():
 b=(ROOT/path).read_bytes();assert sha(b)==r['sha256'];ids=re.findall(r'^\| (TB\d{2}) \|',b.decode(),re.M);assert ids==[f'TB{i:02d}' for i in range(1,19)]
for path,nav in pub['navigation'].items():
 text=(ROOT/path).read_text()
 for ins in nav['insertions']:assert text.count(ins['text'])==1
if (E/'publication-check.zip').exists():
 with zipfile.ZipFile(E/'publication-check.zip') as z:
  assert len(z.namelist())==len(set(z.namelist()))
  pc=json.loads(z.read('publication-check.json'));assert pc['success'] and pc['review_items']==18 and pc['original_tests']==5
  for row in pc['verifiers']:
   assert row['returncode']==0 and z.read(row['stdout_file']).decode().strip()==row['stdout'] and z.read(row['stderr_file']).decode().strip()==row['stderr']
print(json.dumps({'archive_verified':True,'inputs':378,'initial_inputs':338,'supplemental_assets':40,'source_inputs':320,'path_crates':12,'review_items':18,'original_tests':5,'strict_passes':2,'new_confirmed_findings':0,'new_proposals':0,'qemu_runs':0,'owned_cargo_cache_removed_bytes':386763180,'current_input_drift_excluding_exact_own_navigation':drift if opt.current else 'not requested','exact_owned_navigation_changed_since_freeze':own if opt.current else 'not requested'},ensure_ascii=False))
if opt.current:assert not drift,drift
