#!/usr/bin/env python3
import datetime,hashlib,json,os,pathlib,subprocess
repo=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS'); out=repo/'target/os-review-20261003/d90-completion-runs'; cache=repo/'target/d90-completion-root-owned-cargo'; source='crates/sos-kernel/src/lifecycle.rs'
names=['completion_ack_gates_reuse_and_is_exactly_idempotent','acknowledged_completion_requires_exact_vacant_predecessor_for_reuse','boot_root_reservation_skips_unacknowledged_completion_tombstone','start_prepare_retains_an_acknowledged_tombstone_after_occupation','max_generation_completion_ack_retains_retirement','published_final_handle_preflight_rejects_unsupported_prepared_permit_and_live_memory_without_effects','d90_typed_exit_freeze_closes_published_and_pager_dead_domains_and_replays_exactly','d90_typed_exit_freeze_rejects_missing_wait_and_fail_stops_on_live_frozen_split','formal_route_close_start_permit_pre_and_post_commit']
def utc():return datetime.datetime.now(datetime.timezone.utc).isoformat()
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def head():return subprocess.check_output(['git','rev-parse','HEAD'],cwd=repo,text=True).strip()
if cache.exists():raise SystemExit(f'owned cache unexpectedly exists: {cache}')
if out.exists() and any(x.name!='runner.py' for x in out.iterdir()):raise SystemExit(f'evidence directory nonempty; refusing overwrite: {out}')
pre={'utc':utc(),'head':head(),'source':source,'source_sha256':sha(repo/source),'cache_path':str(cache),'cache_initially_absent':True,'evidence_directory':str(out),'declarations':{name:next(i for i,l in enumerate((repo/source).read_text().splitlines(),1) if f'fn {name}(' in l) for name in names}}
(out/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n')
runs=[]
for i,name in enumerate(names,1):
 num=f'{i:02d}'; filt=f'lifecycle::tests::{name}'; argv=['cargo','test','-p','sos-kernel','--lib',filt,'--','--exact','--nocapture']; env=os.environ.copy();env['CARGO_TARGET_DIR']=str(cache)
 start=utc();p=subprocess.run(argv,cwd=repo,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE);end=utc();(out/f'{num}.stdout').write_bytes(p.stdout);(out/f'{num}.stderr').write_bytes(p.stderr)
 text=p.stdout.decode(errors='replace');lines=text.splitlines(); testline=[x for x in lines if x.startswith(f'test {filt} ...')]; results=[x for x in lines if x.startswith('test result:')]; running=[x for x in lines if x.startswith('running ')]
 d={'number':i,'cwd':str(repo),'argv':argv,'env':{'CARGO_TARGET_DIR':str(cache)},'start_utc':start,'end_utc':end,'rc':p.returncode,'source_sha256':sha(repo/source),'stdout_file':f'{num}.stdout','stderr_file':f'{num}.stderr','stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest(),'running_lines':running,'selected_test_lines':testline,'result_lines':results}
 d['selected_count']=1 if any(x=='running 1 test' for x in running) and testline else 0
 d['passed_count']=1 if d['selected_count']==1 and any(x.endswith(' ... ok') for x in testline) and any('1 passed; 0 failed' in x for x in results) else 0
 d['failed_count']=1 if d['selected_count']==1 and any(' ... FAILED' in x for x in testline) else 0
 (out/f'{num}.json').write_text(json.dumps(d,indent=2)+'\n');runs.append(d);print(num,name,'rc',p.returncode,'selected',d['selected_count'],'passed',d['passed_count'],'failed',d['failed_count'],results)
post={'utc':utc(),'head':head(),'source_sha256':sha(repo/source),'cache_path':str(cache),'cache_exists':cache.exists()};(out/'post-run.json').write_text(json.dumps(post,indent=2)+'\n')
summary={'pre_file':'pre-run.json','post_file':'post-run.json','runs':runs,'commands':len(runs),'selected':sum(x['selected_count'] for x in runs),'passed':sum(x['passed_count'] for x in runs),'failed':sum(x['failed_count'] for x in runs),'zero_selected':[x['number'] for x in runs if x['selected_count']==0]};(out/'summary.json').write_text(json.dumps(summary,indent=2)+'\n')
