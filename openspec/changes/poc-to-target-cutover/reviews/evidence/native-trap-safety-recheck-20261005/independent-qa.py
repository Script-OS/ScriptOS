#!/usr/bin/env python3
"""Read-only QA of the published native-trap-safety-recheck tar archive."""
import hashlib, json, pathlib, re, tarfile, sys
ROOT=pathlib.Path(__file__).resolve().parents[5]
E=ROOT/'openspec/changes/poc-to-target-cutover/reviews/evidence/native-trap-safety-recheck-20261005'
OUT=pathlib.Path(__file__).resolve().parent
REPORT=ROOT/'openspec/changes/poc-to-target-cutover/reviews/20261005-native-trap-safety-recheck.md'
def load(p): return json.loads(p.read_text())
def sha(b): return hashlib.sha256(b).hexdigest()
def fail(msg): errors.append(msg)
errors=[]; checks={}
manifest=load(E/'manifest.json'); archive=E/'evidence.tar.gz'; archive_bytes=archive.read_bytes(); arc=manifest['archive']
checks['outer_archive']={'bytes':len(archive_bytes),'sha256':sha(archive_bytes),'expected_bytes':arc['bytes'],'expected_sha256':arc['sha256'],'match':len(archive_bytes)==arc['bytes'] and sha(archive_bytes)==arc['sha256']}
if not checks['outer_archive']['match']: fail('outer archive bytes/hash mismatch')
with tarfile.open(archive,'r:gz') as tf:
 files={}
 for m in tf.getmembers():
  if m.isfile():
   if m.name in files: fail('duplicate archive path '+m.name)
   data=tf.extractfile(m).read(); files[m.name]=data
members=manifest['members']; expected={m['path']:m for m in members}
missing=sorted(set(expected)-set(files)); extra=sorted(set(files)-set(expected)); mismatches=[]
for n,m in expected.items():
 b=files.get(n)
 if b is not None and (len(b)!=m['bytes'] or sha(b)!=m['sha256']): mismatches.append(n)
checks['manifest_members']={'manifest_count':len(members),'archive_file_count':len(files),'missing':missing,'extra':extra,'mismatched':mismatches,'all_match':not missing and not extra and not mismatches}
if not checks['manifest_members']['all_match']: fail('tar member set or member content differs from manifest')
# The published root-side indexes are also independently bound to the archive copies.
sidecars={'source.json':'host/source.json','inventory.json':'inventory/inventory.json','compile-summary.json':'target-check/summary.json','formal-artifacts.json':'formal-callers/artifacts.json'}
sidecar_hashes={}
for name,member in sidecars.items():
 b=files.get(member)
 if b is None: fail('missing archive sidecar source '+member); continue
 external=(E/name).read_bytes(); sidecar_hashes[name]={'bytes':len(external),'sha256':sha(external),'archive_member':member,'archive_identical':external==b}
 if external!=b: fail('published sidecar differs from archive: '+name)
for name in ['summary.json','archive-verification.json']:
 b=(E/name).read_bytes(); sidecar_hashes[name]={'bytes':len(b),'sha256':sha(b),'archive_member':None,'archive_identical':None}
# Source inputs and the separately declared RV64 target input.
src=json.loads(files['host/source.json']); target_path='source/targets/scriptos-rv64.json'; target=files.get(target_path); compile_summary=json.loads(files['target-check/summary.json']); target_meta=compile_summary.get('target_input',{})
source_files=src['files']; source_checks=[]
for r in source_files:
 b=files.get(r['file'])
 if b is None or len(b)!=r['bytes'] or sha(b)!=r['sha256']: source_checks.append(r['path'])
if source_checks: fail('source snapshot mismatch: '+','.join(source_checks[:8]))
extra_target_ok=bool(target is not None and len(target)==target_meta.get('bytes') and sha(target)==target_meta.get('sha256'))
if not extra_target_ok: fail('separate scriptos-rv64 target input mismatch')
checks['original_git_inputs']={'source_json_records':len(source_files),'source_count':src.get('source_count'),'source_hash_mismatches':source_checks,'separate_target_path':target_path,'separate_target_bytes':len(target) if target else None,'separate_target_sha256':sha(target) if target else None,'target_metadata_match':extra_target_ok,'total_original_git_inputs':len(source_files)+(1 if extra_target_ok else 0)}
if len(source_files)!=570 or checks['original_git_inputs']['total_original_git_inputs']!=571: fail('original input count mismatch')
# Input-index labels retain 64 records but deliberately map to 60 unique revision/path identities.
inv=json.loads(files['inventory/inventory.json']); rows=[]
for key in ['diff_paths']:
 for d in inv[key]:
  for snap in ['baseline','repair']:
   v=d.get(snap)
   if isinstance(v,dict) and v.get('file'): rows.append(v)
# Owner docs are source inventory items too, not part of the 64 input labels.
all_index=inv.get('input_snapshots',inv.get('input_index',[]))
# Published inventory includes the explicit reconciliation object in summary; validate its own arithmetic.
sumj=json.loads((E/'summary.json').read_bytes()); rec=sumj['inventory_reconciliation']; invrec=json.loads(files['inventory/reconciliation.json']);
if invrec!=rec: fail('archived inventory reconciliation differs from summary')
# Reconstruct the 64 retained source records from the three snapshot folders; the four selected-baseline copies must match their baseline versions byte-for-byte.
input_paths=[n for n in files if n.startswith('inventory/inputs/') and not n.endswith('/')]; baseline_paths={n.split('/baseline/',1)[1]:n for n in input_paths if '/baseline/' in n}; fix_paths={n.split('/repair/',1)[1]:n for n in input_paths if '/repair/' in n}; selected_paths={n.split('/selected-baseline/',1)[1]:n for n in input_paths if '/selected-baseline/' in n}; selected_match={p:(p in baseline_paths and files[selected_paths[p]]==files[baseline_paths[p]]) for p in selected_paths}
if (len(input_paths),len(baseline_paths),len(fix_paths),len(selected_paths))!=(64,30,30,4) or not all(selected_match.values()): fail('archived input snapshot path counts or duplicate-baseline bytes mismatch')
checks['inventory_labels']={'record_count':rec['record_count'],'unique_snapshot_path_labels':rec['unique_snapshot_path_labels'],'unique_revision_paths':rec['unique_revision_paths'],'repeated_baseline_paths':[x['path'] for x in rec['repeated_baseline_rows']],'repeated_count':len(rec['repeated_baseline_rows']),'archived_input_files':len(input_paths),'baseline_files':len(baseline_paths),'repair_files':len(fix_paths),'selected_baseline_copies':len(selected_paths),'selected_baseline_byte_match':selected_match}
if (rec['record_count'],rec['unique_snapshot_path_labels'],rec['unique_revision_paths'],len(rec['repeated_baseline_rows']))!=(64,64,60,4): fail('inventory record/key count mismatch')
if any(r['path'] not in {x['path'] for x in rec['repeated_baseline_rows']} for r in rec['repeated_baseline_rows']): fail('reconciliation rows malformed')
# Host test identity counts are recomputed from archived raw stdout, including should-panic lines.
host=json.loads(files['host/observations/commands.json']); test_names=['01-runtime-native-default','02-shared-kernel-abi','03-runtime-native-c4','04-system-services-lib-retry','05-scriptos-pm-bin']
pat=re.compile(r'^test (\S+?)(?: - should panic)? \.\.\. (ok|ignored|FAILED)(?: .*)?$',re.M)
run_results=[]; identities=[]
for n in test_names:
 p='host/observations/'+n+'-run.stdout'; out=files[p].decode('utf-8','replace'); records=pat.findall(out); summary=re.findall(r'^test result: .*$',out,re.M)
 expected=[15,39,34,207,7][len(run_results)]
 if len(records)!=expected or len(summary)!=1: fail(f'{n}: test rows or summary count mismatch')
 if any(s!='ok' for _,s in records): fail(f'{n}: non-ok test result')
 run_results.append({'name':n,'test_records':len(records),'summary':summary[0] if summary else None})
 pkg='shared' if n.startswith('02-') else ('scriptos-system-services' if n.startswith(('04-','05-')) else 'runtime-native'); targetname='scriptos-pm' if n.startswith('05-') else 'lib'
 identities.extend((pkg,targetname,t,s) for t,s in records)
unique={(p,t,n) for p,t,n,_ in identities}; hist=host['historic_host54'];
checks['host_tests']={'executions':len(identities),'unique_package_target_names':len(unique),'passed':sum(s=='ok' for *_,s in identities),'ignored':sum(s=='ignored' for *_,s in identities),'failed':sum(s=='FAILED' for *_,s in identities),'groups':run_results,'archived_command_rcs':[(c['name'],c['returncode']) for c in host['commands']],'historic_host54_receipt_claim':hist}
if (len(identities),len(unique),sum(s=='ok' for *_,s in identities),sum(s=='ignored' for *_,s in identities),sum(s=='FAILED' for *_,s in identities))!=(302,287,302,0,0): fail('host test totals mismatch')
if hist.get('historical_count')!=54 or hist.get('historical_unique')!=54 or hist.get('covered_now')!=54 or hist.get('missing_now'): fail('host54 cross-coverage receipt mismatch')
if [c['returncode'] for c in host['commands']] != [0,0,0,101,0,0]: fail('host compile command RC sequence mismatch')
# The E0133 raw-call fixture plus three successful compile-only controls; no fixture is executed.
cc=json.loads(files['target-check/summary.json']); fixture_rows=[]
for f in cc['checks']:
 errs=f.get('errors',[]); codes=[e.get('code',{}).get('code') for e in errs]
 fixture_rows.append({'fixture':f['fixture'],'accepted':f['accepted'],'diagnostic_codes':codes,'matched':f.get('matched')})
if len(fixture_rows)!=4 or sum(x['fixture']=='raw-safe' and 'E0133' in x['diagnostic_codes'] for x in fixture_rows)!=1 or sum(x['accepted'] is True for x in fixture_rows)!=3: fail('compile fixture outcomes mismatch')
checks['compile_only_fixtures']={'rows':fixture_rows,'execution_claim':cc.get('execution'),'all_compile_observations_only':cc.get('execution') is False}
# Ten formal build commands, twelve recorded ELF payloads, each match the actual archived bytes and ELF magic.
formal=json.loads(files['formal-callers/commands.json']); cmds=formal; rcvals=[x.get('returncode') for x in cmds]
if len(cmds)!=10 or any(rc!=0 for rc in rcvals): fail('formal caller command count/RC mismatch')
fa=json.loads(files['formal-callers/artifacts.json']); elfrows=[]; names=set()
for e in fa['artifacts']:
 b=files.get('formal-callers/'+e['file']); ok=bool(b and len(b)==e['bytes'] and sha(b)==e['sha256'] and b[:4]==b'\x7fELF')
 elfrows.append({'binary':e['binary'],'path':'formal-callers/'+e['file'],'bytes':len(b) if b else None,'sha256':sha(b) if b else None,'elf_magic':bool(b and b[:4]==b'\x7fELF'),'matches_metadata':ok}); names.add(e['binary'])
 if not ok: fail('ELF artifact mismatch '+e['file'])
if len(elfrows)!=12 or 'scriptos-native-contract-probe' not in names or sum(1 for x in names if x!='scriptos-native-contract-probe')!=11: fail('ELF role set mismatch')
checks['formal_builds_and_artifacts']={'command_count':len(cmds),'command_rcs':rcvals,'elf_count':len(elfrows),'elf_rows':elfrows,'profile_generation':fa.get('profile_generation'),'signing':fa.get('signing'),'qemu':fa.get('qemu'),'full_formal_gate':fa.get('full_formal_gate')}
# Report anchors and 21 item IDs are checked against literal report bytes; source anchors are from baseline inventory.
report=REPORT.read_text(); ids=re.findall(r'^\| NT(\d{2}) \|',report,re.M)
if ids!=[f'{i:02}' for i in range(1,22)]: fail('report NT IDs are not NT01-NT21 exactly once/in order')
for s in ['trap.rs:2093','memory.rs:178']:
 if s not in report: fail('report anchor missing: '+s)
if inv.get('rust_diff_count')!=26 or len(inv.get('rust_diff_paths',[]))!=26: fail('inventory Rust path count mismatch')
report_section=report.split('## 26 个 Rust 路径的 consumer 对账',1)[1].split('\n## ',1)[0]
report_paths=[p.rsplit('/',1)[-1] for p in inv['rust_diff_paths']]
report_paths_present={p:(p in report_section) for p in report_paths}
if not all(report_paths_present.values()): fail('report consumer table misses Rust path(s)')
trap_base=files['inventory/inputs/baseline/crates/runtime-native/src/trap.rs'].decode('utf8','replace').splitlines(); mem_base=files['inventory/inputs/baseline/crates/runtime-native/src/memory.rs'].decode('utf8','replace').splitlines()
trap_2093=trap_base[2092] if len(trap_base)>=2093 else None; mem_178=mem_base[177] if len(mem_base)>=178 else None
if not trap_2093 or 'invoke' not in trap_2093 or not mem_178 or 'poll' not in mem_178: fail('physical source anchor line mismatch')
checks['report_scope']={'report_path':str(REPORT.relative_to(ROOT)),'nt_ids':ids,'nt_count':len(ids),'raw_invoke_anchor':'trap.rs:2093' in report,'memory_poll_anchor':'memory.rs:178' in report,'rust_diff_count':inv.get('rust_diff_count'),'all_26_paths_in_consumer_table':all(report_paths_present.values()),'anchor_trap_2093':trap_2093,'anchor_memory_178':mem_178,'full_formal_gate':fa.get('full_formal_gate'),'profile_generation':fa.get('profile_generation'),'signing':fa.get('signing'),'qemu':fa.get('qemu')}
if any(fa.get(k) is not False for k in ['full_formal_gate','profile_generation','signing','qemu']): fail('evidence boundary flags do not explicitly remain false')
result={'success':not errors,'evidence_dir':str(E.relative_to(ROOT)),'archive':str(archive.relative_to(ROOT)),'checks':checks,'errors':errors,'scope_note':'Read-only archive/member/hash and stdout metadata QA; no Cargo, test, guest, signing, QEMU or archive program execution.'}
(OUT/'qa.json').write_text(json.dumps(result,ensure_ascii=False,indent=2)+'\n')
md=['# Native trap safety publication QA','',f"Result: **{'PASS' if result['success'] else 'FAIL'}**",'',f"Verified archive members: {checks['manifest_members']['manifest_count']}; original Git inputs: {checks['original_git_inputs']['total_original_git_inputs']} (570 source snapshot records plus one target spec).",f"Inventory labels: {checks['inventory_labels']['record_count']} records, {checks['inventory_labels']['unique_revision_paths']} unique `(revision,path)` keys; four selected-baseline duplicates are explicitly reconciled.",f"Host suites: {checks['host_tests']['executions']} executions / {checks['host_tests']['unique_package_target_names']} unique identities; all 302 passed; prior 54 identities are reported covered.",f"Compile-only fixtures: one raw safe call rejected with E0133; three controls compiled; fixture execution flag is `{checks['compile_only_fixtures']['execution_claim']}`.",f"Formal caller builds: {checks['formal_builds_and_artifacts']['command_count']} RC0 commands; {checks['formal_builds_and_artifacts']['elf_count']} archived ELF files (11 service roots plus contract probe). Profile generation, signing, QEMU and full formal gate remain false.",f"Report scope: {checks['report_scope']['nt_count']} NT items; 26 Rust diff paths; source anchors `trap.rs:2093` and `memory.rs:178`.",'','This checker only read the published archive and sidecar files. It did not run archived programs, Cargo, tests, signing, or QEMU.','']
if errors: md += ['Findings:','']+['- '+x for x in errors]+['']
(OUT/'qa.md').write_text('\n'.join(md))
print(json.dumps({'success':result['success'],'errors':errors,'archive_members':len(members),'archive_files':len(files),'inputs':checks['original_git_inputs']['total_original_git_inputs'],'host':checks['host_tests']['executions'],'unique':checks['host_tests']['unique_package_target_names'],'formal_commands':len(cmds),'elfs':len(elfrows),'nt':len(ids)},ensure_ascii=False))
if errors: sys.exit(1)
