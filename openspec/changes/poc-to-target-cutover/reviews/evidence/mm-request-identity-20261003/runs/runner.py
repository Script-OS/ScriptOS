#!/usr/bin/env python3
import datetime,hashlib,json,os,pathlib,subprocess
repo=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS'); wt=pathlib.Path('/Users/lordcasser/.codex/worktrees/mm-runtime-review/ScriptOS'); out=repo/'target/os-review-20261003/mm-request-identity-runs'
targets={'root':repo/'target/mm-request-identity-root-owned-cargo','observation':repo/'target/mm-request-identity-observation-owned-cargo'}
files=['Cargo.lock','crates/system-services/Cargo.toml','crates/system-services/src/mm_registry.rs','crates/sos-kernel/Cargo.toml','crates/sos-kernel/src/boot_generation.rs']
def utc(): return datetime.datetime.now(datetime.timezone.utc).isoformat()
def sha(p): return hashlib.sha256(p.read_bytes()).hexdigest()
def head(cwd): return subprocess.check_output(['git','rev-parse','HEAD'],cwd=cwd,text=True).strip()
def states(cwd): return {x:sha(cwd/x) for x in files}
for key,p in targets.items():
 if p.exists(): raise SystemExit(f'{key} target unexpectedly exists: {p}')
pre={'utc':utc(),'root_head':head(repo),'worktree_head':head(wt),'root_sha256':states(repo),'worktree_sha256':states(wt),'targets_initially_absent':{k:not p.exists() for k,p in targets.items()},'target_paths':{k:str(p) for k,p in targets.items()},'declarations':{'worktree:crates/system-services/src/mm_registry.rs:3033':'review_pinned_dma_request_namespace_observation','root:crates/sos-kernel/src/boot_generation.rs:20478':'production_driver_maps_mmio_from_layout_reservation_without_ready'}}
(out/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n')
commands=[
 ('01','root','scriptos-system-services','c4-memory-import','mm_registry::tests::',None),
 ('02','root','sos-kernel','formal-c3,c4-memory-import','boot_generation::tests::production_driver_maps_mmio_from_layout_reservation_without_ready','--exact'),
 ('03','observation','scriptos-system-services','c4-memory-import','mm_registry::tests::review_pinned_dma_request_namespace_observation','--exact'),
]
runs=[]
for num,which,pkg,features,flt,exact in commands:
 cwd=repo if which=='root' else wt; target=targets['root' if which=='root' else 'observation']
 argv=['cargo','test','--locked','--offline','-p',pkg,'--lib','--features',features,flt,'--']
 if exact: argv.append(exact)
 argv.append('--nocapture' if num=='03' else '--test-threads=1')
 if num=='03': argv.append('--test-threads=1')
 env=os.environ.copy(); env.update(CARGO_TARGET_DIR=str(target),RUST_MIN_STACK='67108864')
 start=utc(); p=subprocess.run(argv,cwd=cwd,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE); end=utc()
 (out/f'{num}.stdout').write_bytes(p.stdout); (out/f'{num}.stderr').write_bytes(p.stderr)
 text=p.stdout.decode(errors='replace')
 lines=text.splitlines(); run={'number':num,'checkout':which,'cwd':str(cwd),'argv':argv,'env':{'CARGO_TARGET_DIR':str(target),'RUST_MIN_STACK':'67108864'},'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_file':f'{num}.stdout','stderr_file':f'{num}.stderr','stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest(),'running_lines':[x for x in lines if x.startswith('running ')],'test_lines':[x for x in lines if x.startswith('test ')],'result_lines':[x for x in lines if x.startswith('test result:')],'diagnostic_lines':[x for x in lines if 'MM_REQUEST_NAMESPACE_DIAGNOSTIC' in x]}
 (out/f'{num}.json').write_text(json.dumps(run,indent=2)+'\n'); runs.append(run)
 print(num,'rc=',p.returncode,'running=',run['running_lines'],'result=',run['result_lines'])
post={'utc':utc(),'root_head':head(repo),'worktree_head':head(wt),'root_sha256':states(repo),'worktree_sha256':states(wt),'target_exists':{k:p.exists() for k,p in targets.items()}}
(out/'post-run.json').write_text(json.dumps(post,indent=2)+'\n')
summary={'runs':runs,'pre_file':'pre-run.json','post_file':'post-run.json','passed':sum(int(x.split(' passed;')[0].split()[-1]) for r in runs for x in r['result_lines'] if ' passed;' in x),'failed':sum(int(x.split(' failed;')[0].split()[-1]) for r in runs for x in r['result_lines'] if ' failed;' in x)}
(out/'summary.json').write_text(json.dumps(summary,indent=2)+'\n')
