#!/usr/bin/env python3
import datetime,hashlib,json,os,pathlib,subprocess,re
repo=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS'); out=repo/'target/os-review-20261003/dependency-load-runs'; cache=repo/'target/dependency-load-root-owned-cargo'
sources=['crates/packaging/tests/dependency_bindings.rs','crates/packaging/tests/dependency_resources_services.rs','crates/packaging/tests/native_code_variants.rs','crates/packaging/tests/native_code_closure_corpus.rs','crates/shared/tests/dependency_forest.rs','Cargo.lock']
def utc():return datetime.datetime.now(datetime.timezone.utc).isoformat()
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def head():return subprocess.check_output(['git','rev-parse','HEAD'],cwd=repo,text=True).strip()
def state():return {f:sha(repo/f) for f in sources}
if cache.exists():raise SystemExit(f'owned cache exists: {cache}')
if any(x.name!='runner.py' for x in out.iterdir()):raise SystemExit('evidence dir unexpectedly nonempty')
pre={'utc':utc(),'head':head(),'source_sha256':state(),'cache':str(cache),'cache_initially_absent':True,'source_files':sources[:-1]}
(out/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n')
cmds=[('01',['cargo','test','--locked','--offline','-p','packaging','--test','dependency_bindings','--test','dependency_resources_services','--test','native_code_variants','--test','native_code_closure_corpus']),('02',['cargo','test','--locked','--offline','-p','shared','--test','dependency_forest'])]
runs=[]
for num,argv in cmds:
 env=os.environ.copy();env['CARGO_TARGET_DIR']=str(cache);start=utc();p=subprocess.run(argv,cwd=repo,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE);end=utc()
 (out/f'{num}.stdout').write_bytes(p.stdout);(out/f'{num}.stderr').write_bytes(p.stderr)
 text=p.stdout.decode(errors='replace');lines=text.splitlines()
 # Derive per binary blocks from Cargo's Running line and next test result line.
 blocks=[]; current=None
 for line in lines:
  if line.startswith('     Running '):
   if current: blocks.append(current)
   current={'binary':line.strip(),'running':None,'tests':[],'result':None}
  elif line.startswith('running ') and current: current['running']=line
  elif line.startswith('test ') and current: current['tests'].append(line)
  elif line.startswith('test result:') and current: current['result']=line; blocks.append(current); current=None
 if current: blocks.append(current)
 for b in blocks:
  m=re.search(r'running (\d+) tests?',b.get('running') or '')
  b['selected_count']=int(m.group(1)) if m else 0
  b['passed_count']=int(re.search(r'(\d+) passed;',b['result']).group(1)) if b.get('result') and re.search(r'(\d+) passed;',b['result']) else 0
  b['failed_count']=int(re.search(r'(\d+) failed;',b['result']).group(1)) if b.get('result') and re.search(r'(\d+) failed;',b['result']) else 0
  b['filtered_count']=int(re.search(r'(\d+) filtered out',b['result']).group(1)) if b.get('result') and re.search(r'(\d+) filtered out',b['result']) else 0
 d={'number':num,'cwd':str(repo),'argv':argv,'env':{'CARGO_TARGET_DIR':str(cache)},'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_file':f'{num}.stdout','stderr_file':f'{num}.stderr','stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest(),'binaries':blocks}
 (out/f'{num}.json').write_text(json.dumps(d,indent=2)+'\n');runs.append(d);print(num,'rc',p.returncode,[(x['selected_count'],x['passed_count'],x['failed_count'],x['filtered_count']) for x in blocks])
post={'utc':utc(),'head':head(),'source_sha256':state(),'cache':str(cache),'cache_exists':cache.exists()};(out/'post-run.json').write_text(json.dumps(post,indent=2)+'\n')
summary={'runs':runs,'pre':'pre-run.json','post':'post-run.json','commands':len(runs),'actual_binaries':sum(len(x['binaries']) for x in runs),'selected':sum(b['selected_count'] for r in runs for b in r['binaries']),'passed':sum(b['passed_count'] for r in runs for b in r['binaries']),'failed':sum(b['failed_count'] for r in runs for b in r['binaries']),'zero_selected_binaries':[b['binary'] for r in runs for b in r['binaries'] if b['selected_count']==0]};(out/'summary.json').write_text(json.dumps(summary,indent=2)+'\n')
