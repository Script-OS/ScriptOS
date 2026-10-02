#!/usr/bin/env python3
"""Run only pre-inventoried namespace/action/related-identity complement tests."""
from __future__ import annotations
import datetime as dt, hashlib, json, os, re, shutil, subprocess, sys
from pathlib import Path
E=Path(__file__).resolve().parent
ROOT=E.parents[3]
OWNED=ROOT/'target/namespace-identity-complement-owned-cargo'
PREVIOUS=ROOT/'target/os-review-20261003/namespace-identity-checks/final.json'
TEST_FILE='crates/packaging/tests/dependency_resources_services.rs'
FILTERS=['related_projection','same_action_name_is_resolved_by_workspace_and_user_domain','action_aliases','external_targets','native_content_and_related_digests','runtime_shared_use_and_provider_self_cycle']
LIB_FILTER='native_correspondence::tests::package_conflicts_use_one_eligible_snapshot'
def utc(): return dt.datetime.now(dt.timezone.utc).isoformat(timespec='seconds')
def run_capture(label,argv,env):
 s=utc(); p=subprocess.run(argv,cwd=ROOT,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE); e=utc()
 (E/f'pre-{label}.stdout').write_bytes(p.stdout); (E/f'pre-{label}.stderr').write_bytes(p.stderr)
 return {'argv':argv,'start_utc':s,'end_utc':e,'rc':p.returncode,'stdout_file':f'pre-{label}.stdout','stderr_file':f'pre-{label}.stderr','stdout':p.stdout.decode(errors='replace'),'stderr':p.stderr.decode(errors='replace')}
def declarations():
 lines=(ROOT/TEST_FILE).read_text().splitlines(); result=[]
 for i,line in enumerate(lines):
  if re.match(r'\s*#\[test\]\s*$',line):
   for j in range(i+1,min(i+10,len(lines))):
    m=re.match(r'\s*fn ([A-Za-z0-9_]+)\s*\(',lines[j])
    if m: result.append({'name':m.group(1),'line':j+1}); break
 return result
def sha_snapshot(paths): return {p:hashlib.sha256((ROOT/p).read_bytes()).hexdigest() for p in paths}
def main():
 prev=json.loads(PREVIOUS.read_text())
 prev_names=prev['unique_test_names']; prev_basenames={n.rsplit('::',1)[-1] for n in prev_names}
 decl=declarations(); by_filter={f:[x for x in decl if f in x['name']] for f in FILTERS}
 flat=[x for group in by_filter.values() for x in group]
 duplicates={f:[x['name'] for x in xs if x['name'].rsplit('::',1)[-1] in prev_basenames] for f,xs in by_filter.items()}
 intra=[]; seen=set()
 for x in flat:
  if x['name'] in seen: intra.append(x['name'])
  seen.add(x['name'])
 if any(duplicates.values()) or intra:
  (E/'selection-blocked.json').write_text(json.dumps({'overlap_with_previous':duplicates,'overlap_within_complement':intra},indent=2)+'\n')
  return 42
 source_paths=list(prev['source_sha256_before'].keys())
 initial_exists=OWNED.exists()
 pre={'recorded_utc':utc(),'root':str(ROOT),'head_expected':'cfb45d76c48f7c13fb74a3d49e68c9b71e065908','owned_target':str(OWNED),'owned_target_initially_exists':initial_exists,'unique_before_names_count':len(prev_names),'previous_name_overlap_by_filter':duplicates,'intra_complement_duplicates':intra,'candidate_tests_by_filter':by_filter,'lib_filter':LIB_FILTER,'feature_env':{'CARGO_TARGET_DIR':str(OWNED),'RUST_MIN_STACK':'67108864'},'checks':[]}
 (E/'pre-run.stdout').write_text('OWNED_TARGET_EXISTS\n' if initial_exists else 'OWNED_TARGET_ABSENT\n'); (E/'pre-run.stderr').write_text('')
 if initial_exists:
  (E/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n'); return 41
 env=os.environ.copy(); env.update(pre['feature_env'])
 keys=['PATH','CARGO_HOME','RUSTUP_HOME','RUSTUP_TOOLCHAIN','RUSTC','RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS']
 pre['inherited_cargo_environment']={k:os.environ[k] for k in keys if k in os.environ}
 checks=[('head',['git','rev-parse','HEAD']),('status',['git','status','--short']),('tracked-diff',['git','diff','--quiet']),('index-diff',['git','diff','--cached','--quiet']),('disk-du',['du','-sk',str(ROOT/'target')]),('disk-df',['df','-k',str(ROOT/'target')]),('rustc',['rustc','--version']),('cargo',['cargo','--version'])]
 for label,argv in checks:
  r=run_capture(label,argv,env); pre['checks'].append(r)
 pre['head']=next(x['stdout'].strip() for x in pre['checks'] if x['argv']==['git','rev-parse','HEAD'])
 pre['source_sha256_before']=sha_snapshot(source_paths)
 pre['source_paths']=source_paths
 pre['planned_commands']=[['cargo','test','-p','packaging','--test','dependency_resources_services',f,'--','--nocapture'] for f in FILTERS]+[['cargo','test','-p','packaging','--lib',LIB_FILTER,'--','--exact','--nocapture']]
 (E/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n')
 if pre['head']!=pre['head_expected'] or any(x['rc']!=0 for x in pre['checks']): return 43
 records=[]; stop=False
 for i,argv in enumerate(pre['planned_commands'],1):
  ident=f'{i:02d}-'+(FILTERS[i-1] if i<=len(FILTERS) else 'native-correspondence-lib')
  rec={'id':ident,'argv':argv,'env':pre['feature_env']|pre['inherited_cargo_environment'],'start_utc':utc()}
  p=subprocess.run(argv,cwd=ROOT,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
  rec['end_utc']=utc(); rec['rc']=p.returncode
  so=f'{ident}.stdout'; se=f'{ident}.stderr'; (E/so).write_bytes(p.stdout); (E/se).write_bytes(p.stderr)
  rec['stdout_file']=so; rec['stderr_file']=se
  txt=p.stdout.decode(errors='replace'); rec['test_names']=re.findall(r'(?m)^test (.+?) \.\.\. (?:ok|FAILED)$',txt)
  m=re.search(r'test result: .*?(\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out',txt)
  rec['summary']=dict(zip(['passed','failed','ignored','measured','filtered_out'],map(int,m.groups()))) if m else None
  records.append(rec); (E/'commands.json').write_text(json.dumps(records,indent=2)+'\n')
  print(f'{ident}: rc={rec["rc"]}, tests={len(rec["test_names"])}, summary={rec["summary"]}')
  if p.returncode: stop=True; break
 after_sha=sha_snapshot(source_paths)
 post=[]
 for label,argv in [('head',['git','rev-parse','HEAD']),('status',['git','status','--short']),('tracked-diff',['git','diff','--quiet']),('index-diff',['git','diff','--cached','--quiet'])]: post.append((label,run_capture('post-'+label,argv,env)))
 names=[n for c in records for n in c['test_names']]; qualified=set(names)
 union={*prev_names,*qualified}
 cleanup=None
 if records and not stop and all(r['rc']==0 for r in records):
  cleanup={'start_utc':utc(),'target':str(OWNED),'du_argv':['du','-sk',str(OWNED)]}
  d=subprocess.run(cleanup['du_argv'],cwd=ROOT,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
  (E/'cleanup-du.stdout').write_bytes(d.stdout); (E/'cleanup-du.stderr').write_bytes(d.stderr)
  cleanup.update({'du_rc':d.returncode,'du_stdout_file':'cleanup-du.stdout','du_stderr_file':'cleanup-du.stderr','remove_start_utc':utc()})
  try: shutil.rmtree(OWNED); cleanup['remove_rc']=0; cleanup['remove_error']=None
  except Exception as exc: cleanup['remove_rc']=1; cleanup['remove_error']=repr(exc)
  cleanup['end_utc']=utc(); cleanup['exists_after']=OWNED.exists()
 final={'recorded_utc':utc(),'head_before':pre['head'],'head_after':post[0][1]['stdout'].strip(),'command_count':len(records),'test_execution_count':sum(len(c['test_names']) for c in records),'complement_unique_test_count':len(qualified),'complement_test_names':sorted(qualified),'overlap_with_prior_actual_names':sorted({n for n in qualified if n.rsplit('::',1)[-1] in prev_basenames}),'prior_unique_test_count':len(prev_names),'combined_unique_union_count':len(union),'all_rc_zero':bool(records) and all(r['rc']==0 for r in records),'source_sha256_before':pre['source_sha256_before'],'source_sha256_after':after_sha,'source_inputs_unchanged':pre['source_sha256_before']==after_sha,'post_checks':{label:{'rc':r['rc'],'stdout_file':r['stdout_file'],'stderr_file':r['stderr_file']} for label,r in post},'cleanup':cleanup,'scope_limit':'Supplement only; host tests for action/related/external static Native identity. Does not establish runtime /app or /deps success and does not run guest code or old ELF dynamic parser target.'}
 (E/'source-sha-after.json').write_text(json.dumps(after_sha,indent=2)+'\n'); (E/'final.json').write_text(json.dumps(final,indent=2)+'\n')
 return 1 if stop else 0
if __name__=='__main__': raise SystemExit(main())
