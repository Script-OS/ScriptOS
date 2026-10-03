#!/usr/bin/env python3
import datetime,hashlib,json,os,pathlib,subprocess
repo=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS'); cwd=pathlib.Path('/Users/lordcasser/.codex/worktrees/mm-runtime-review/ScriptOS'); target=repo/'target/mm-request-identity-observation-owned-cargo'; out=repo/'target/os-review-20261003/mm-request-identity-runs'
files=['Cargo.lock','crates/system-services/Cargo.toml','crates/system-services/src/mm_registry.rs']
def utc():return datetime.datetime.now(datetime.timezone.utc).isoformat()
def sha(p):return hashlib.sha256((cwd/p).read_bytes()).hexdigest()
def state():return {f:sha(f) for f in files}
def head():return subprocess.check_output(['git','rev-parse','HEAD'],cwd=cwd,text=True).strip()
if not target.exists():raise SystemExit(f'expected existing observation target missing: {target}')
pre={'utc':utc(),'head':head(),'source_sha256':state(),'target':str(target),'target_exists':True}
(out/'04-pre.json').write_text(json.dumps(pre,indent=2)+'\n')
argv=['cargo','test','--locked','--offline','-p','scriptos-system-services','--lib','--features','c4-memory-import','mm_registry::tests::review_pinned_dma_request_namespace_observation','--','--exact','--nocapture','--test-threads=1']
env=os.environ.copy();env.update(CARGO_TARGET_DIR=str(target),RUST_MIN_STACK='67108864')
start=utc(); p=subprocess.run(argv,cwd=cwd,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE); end=utc()
(out/'04.stdout').write_bytes(p.stdout);(out/'04.stderr').write_bytes(p.stderr)
text=p.stdout.decode(errors='replace'); lines=text.splitlines(); name='mm_registry::tests::review_pinned_dma_request_namespace_observation'; diag=[x for x in lines if 'MM_PINNED_DMA_REQUEST_NAMESPACE' in x]
meta={'number':'04','cwd':str(cwd),'argv':argv,'env':{'CARGO_TARGET_DIR':str(target),'RUST_MIN_STACK':'67108864'},'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_file':'04.stdout','stderr_file':'04.stderr','stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest(),'running_lines':[x for x in lines if x.startswith('running ')],'test_lines':[x for x in lines if x.startswith('test ')],'result_lines':[x for x in lines if x.startswith('test result:')],'diagnostic_lines':diag}
meta['selected_exactly_one']=('running 1 test' in meta['running_lines']) and any(x.startswith(f'test {name} ...') for x in meta['test_lines'])
meta['passed']=meta['selected_exactly_one'] and any('1 passed; 0 failed' in x for x in meta['result_lines'])
meta['three_case_diagnostics']=len(diag)==3
(out/'04.json').write_text(json.dumps(meta,indent=2)+'\n')
post={'utc':utc(),'head':head(),'source_sha256':state(),'target':str(target),'target_exists':target.exists()}
(out/'04-post.json').write_text(json.dumps(post,indent=2)+'\n')
summary={'run':'04.json','pre':'04-pre.json','post':'04-post.json','selected_passed_with_three_diagnostics':meta['passed'] and meta['three_case_diagnostics']}
(out/'04-summary.json').write_text(json.dumps(summary,indent=2)+'\n')
print('rc',p.returncode,'selected',meta['selected_exactly_one'],'passed',meta['passed'],'diagnostic_lines',len(diag),meta['result_lines'])
