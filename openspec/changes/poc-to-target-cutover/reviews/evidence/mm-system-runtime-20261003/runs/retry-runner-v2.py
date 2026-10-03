#!/usr/bin/env python3
import datetime, hashlib, json, os, pathlib, subprocess
root=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS')
checkout=pathlib.Path('/Users/lordcasser/.codex/worktrees/mm-runtime-review/ScriptOS')
target=root/'target/mm-runtime-audit-observation-owned-cargo'
outdir=root/'target/os-review-20261003/mm-runtime-runs'
inputs=['crates/system-services/src/mm_registry.rs','crates/sos-kernel/src/boot_generation.rs','crates/system-services/Cargo.toml','crates/sos-kernel/Cargo.toml','Cargo.lock']
def sha(path):
 h=hashlib.sha256(); f=open(path,'rb')
 for b in iter(lambda:f.read(1024*1024),b''): h.update(b)
 f.close(); return h.hexdigest()
def utc(): return datetime.datetime.now(datetime.timezone.utc).isoformat()
def head(): return subprocess.check_output(['git','rev-parse','HEAD'],cwd=checkout,text=True).strip()
def states(): return {x:sha(checkout/x) for x in inputs}
if not target.exists(): raise SystemExit(f'retry target missing: {target}')
pre={'utc':utc(),'head':head(),'sources_sha256':states(),'target':str(target),'target_exists':True}
(outdir/'retry-v2-pre.json').write_text(json.dumps(pre,indent=2)+'\n')
items=[('09','scriptos-system-services','c4-memory-import','mm_registry::tests::review_bulk_profile_second_request_observation','MM_BULK_PROFILE_DIAGNOSTIC'),('10','sos-kernel','formal-c3,c4-memory-import','boot_generation::tests::review_bulk_profile_second_request_observation','KERNEL_BULK_PROFILE_DIAGNOSTIC')]
runs=[]
for num,pkg,features,flt,diag in items:
 argv=['cargo','test','--locked','--offline','-p',pkg,'--lib','--features',features,flt,'--','--exact','--nocapture','--test-threads=1']
 env=os.environ.copy(); env.update(CARGO_TARGET_DIR=str(target),RUST_MIN_STACK='67108864')
 start=utc(); p=subprocess.run(argv,cwd=checkout,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE); end=utc()
 out=p.stdout; err=p.stderr; (outdir/f'{num}.stdout').write_bytes(out); (outdir/f'{num}.stderr').write_bytes(err)
 text=out.decode(errors='replace')
 summary={'number':int(num),'cwd':str(checkout),'argv':argv,'env':{'CARGO_TARGET_DIR':str(target),'RUST_MIN_STACK':'67108864'},'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_file':f'{num}.stdout','stderr_file':f'{num}.stderr','stdout_sha256':hashlib.sha256(out).hexdigest(),'stderr_sha256':hashlib.sha256(err).hexdigest(),'running_lines':[x for x in text.splitlines() if x.startswith('running ')],'test_lines':[x for x in text.splitlines() if x.startswith('test ')],'result_lines':[x for x in text.splitlines() if x.startswith('test result:')],'diagnostic_lines':[x for x in text.splitlines() if diag in x]}
 summary['selected_one_target_test']=any('running 1 test'==x for x in summary['running_lines']) and any(f'test {flt} ... ok'==x for x in summary['test_lines'])
 summary['diagnostic_seen']=bool(summary['diagnostic_lines'])
 (outdir/f'{num}.json').write_text(json.dumps(summary,indent=2)+'\n'); runs.append(summary)
 print(num,'rc',p.returncode,'selected',summary['selected_one_target_test'],'diagnostic',summary['diagnostic_seen'],summary['result_lines'])
post={'utc':utc(),'head':head(),'sources_sha256':states(),'target':str(target),'target_exists':target.exists()}
(outdir/'retry-v2-post.json').write_text(json.dumps(post,indent=2)+'\n')
allgood=all(x['selected_one_target_test'] and x['diagnostic_seen'] and x['rc']==0 for x in runs)
(outdir/'retry-v2-summary.json').write_text(json.dumps({'pre_file':'retry-v2-pre.json','runs':runs,'post_file':'retry-v2-post.json','all_expected_observations_executed_and_logged':allgood},indent=2)+'\n')
