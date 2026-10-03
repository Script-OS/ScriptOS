#!/usr/bin/env python3
import datetime,hashlib,json,os,pathlib,subprocess
repo=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS'); out=repo/'target/os-review-20261003/scheduler-time-runs'; cache=repo/'target/scheduler-time-root-owned-cargo'; selection=json.loads((repo/'target/os-review-20261003/scheduler-time-selection.json').read_text())
sources=['crates/sos-kernel/src/formal_runtime.rs','crates/sos-kernel/src/wait.rs','crates/sos-kernel/src/production_runtime.rs','crates/sos-kernel/src/lifecycle.rs','crates/sos-kernel/src/boot_generation.rs','Cargo.lock']
def utc():return datetime.datetime.now(datetime.timezone.utc).isoformat()
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def head():return subprocess.check_output(['git','rev-parse','HEAD'],cwd=repo,text=True).strip()
def state():return {f:sha(repo/f) for f in sources}
if head()!=selection['baseline_head']:raise SystemExit('HEAD mismatch')
if cache.exists():raise SystemExit('owned cache exists; refusing')
if any(x.name!='runner.py' for x in out.iterdir()):raise SystemExit('raw directory nonempty; refusing')
pre={'utc':utc(),'head':head(),'source_sha256':state(),'cache':str(cache),'cache_initially_absent':True,'selection_file':'target/os-review-20261003/scheduler-time-selection.json','selection_count':len(selection['tests']),'selection':selection['tests']}
(out/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n');runs=[];stopped=None
for i,t in enumerate(selection['tests'],1):
 name=t['name'];argv=['cargo','test','--locked','--offline','-p','sos-kernel','--features','formal-c3,c4-memory-import','--lib',name,'--','--exact','--nocapture','--test-threads=1'];env=os.environ.copy();env.update(CARGO_TARGET_DIR=str(cache),RUST_MIN_STACK='67108864')
 start=utc();p=subprocess.run(argv,cwd=repo,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE);end=utc();n=f'{i:02d}'
 (out/f'{n}.stdout').write_bytes(p.stdout);(out/f'{n}.stderr').write_bytes(p.stderr)
 text=p.stdout.decode(errors='replace');lines=text.splitlines();testlines=[x for x in lines if x.startswith('test ')];results=[x for x in lines if x.startswith('test result:')];running=[x for x in lines if x.startswith('running ')]
 selected='running 1 test' in running and any(x.startswith(f'test {name} ...') for x in testlines)
 passed=selected and any(x.startswith(f'test {name} ... ok') for x in testlines) and any('1 passed; 0 failed' in x for x in results)
 failed=selected and any(x.startswith(f'test {name} ... FAILED') for x in testlines)
 d={'number':i,'name':name,'kind':t['kind'],'declaration_file':t['file'],'declaration_line':t['line'],'cwd':str(repo),'argv':argv,'env':{'CARGO_TARGET_DIR':str(cache),'RUST_MIN_STACK':'67108864'},'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_file':f'{n}.stdout','stderr_file':f'{n}.stderr','stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest(),'running_lines':running,'test_lines':testlines,'result_lines':results,'selected_count':int(selected),'passed_count':int(passed),'failed_count':int(failed)}
 (out/f'{n}.json').write_text(json.dumps(d,indent=2)+'\n');runs.append(d);print(n,name,'rc',p.returncode,'selected',d['selected_count'],'passed',d['passed_count'])
 if p.returncode!=0 or not selected or not passed:
  stopped={'after_command':i,'reason':'nonzero RC, zero selection, or test failure; automatic continuation stopped'};break
post={'utc':utc(),'head':head(),'source_sha256':state(),'cache':str(cache),'cache_exists':cache.exists()};(out/'post-run.json').write_text(json.dumps(post,indent=2)+'\n')
summary={'pre':'pre-run.json','post':'post-run.json','requested_commands':len(selection['tests']),'executed_commands':len(runs),'selected':sum(x['selected_count'] for x in runs),'passed':sum(x['passed_count'] for x in runs),'failed':sum(x['failed_count'] for x in runs),'stopped':stopped};(out/'summary.json').write_text(json.dumps(summary,indent=2)+'\n')
