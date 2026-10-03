#!/usr/bin/env python3
import datetime,hashlib,json,os,pathlib,subprocess
repo=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS'); work=pathlib.Path('/Users/lordcasser/.codex/worktrees/mm-runtime-review/ScriptOS'); target=repo/'target/mm-runtime-audit-observation-owned-cargo'; out=repo/'target/os-review-20261003/mm-runtime-runs'
files=['crates/system-services/src/mm_registry.rs','crates/sos-kernel/src/boot_generation.rs','crates/system-services/Cargo.toml','crates/sos-kernel/Cargo.toml','Cargo.lock']
def utc(): return datetime.datetime.now(datetime.timezone.utc).isoformat()
def sha(p): return hashlib.sha256((work/p).read_bytes()).hexdigest()
def head(): return subprocess.check_output(['git','rev-parse','HEAD'],cwd=work,text=True).strip()
if not target.exists(): raise SystemExit(f'owned target absent; expected existing target: {target}')
pre={'utc':utc(),'head':head(),'sha256':{f:sha(f) for f in files},'target':str(target),'target_exists':True}
(out/'11-pre.json').write_text(json.dumps(pre,indent=2)+'\n')
argv=['cargo','test','--locked','--offline','-p','scriptos-system-services','--lib','--features','c4-memory-import','mm_registry::tests::review_bulk_profile_second_request_observation','--','--exact','--nocapture','--test-threads=1']
env=os.environ.copy(); env.update(CARGO_TARGET_DIR=str(target),RUST_MIN_STACK='67108864')
start=utc(); p=subprocess.run(argv,cwd=work,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE); end=utc()
(out/'11.stdout').write_bytes(p.stdout); (out/'11.stderr').write_bytes(p.stderr)
text=p.stdout.decode(errors='replace'); test='mm_registry::tests::review_bulk_profile_second_request_observation'; diag=[x for x in text.splitlines() if 'MM_BULK_PROFILE_DIAGNOSTIC' in x]
meta={'number':11,'cwd':str(work),'argv':argv,'env':{'CARGO_TARGET_DIR':str(target),'RUST_MIN_STACK':'67108864'},'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest(),'stdout_file':'11.stdout','stderr_file':'11.stderr','running_one_test':'running 1 test' in text,'selected_test_lines':[x for x in text.splitlines() if x.startswith('test '+test+' ...')],'result_lines':[x for x in text.splitlines() if x.startswith('test result:')],'diagnostic_lines':diag,'declared_owner_virtual_pages_7_seen':any('declared_owner_virtual_pages=7' in x for x in diag)}
meta['passed']=any(x.startswith(f'test {test} ... ok') for x in meta['selected_test_lines']) and any('1 passed; 0 failed' in x for x in meta['result_lines'])
(out/'11.json').write_text(json.dumps(meta,indent=2)+'\n')
post={'utc':utc(),'head':head(),'sha256':{f:sha(f) for f in files},'target':str(target),'target_exists':target.exists()}
(out/'11-post.json').write_text(json.dumps(post,indent=2)+'\n')
summary={'run':'11.json','pre':'11-pre.json','post':'11-post.json','executed_and_expected_diagnostic':meta['rc']==0 and meta['running_one_test'] and meta['passed'] and meta['declared_owner_virtual_pages_7_seen']}
(out/'11-summary.json').write_text(json.dumps(summary,indent=2)+'\n')
print(meta['rc'],meta['running_one_test'],meta['passed'],meta['declared_owner_virtual_pages_7_seen'],meta['result_lines'])
