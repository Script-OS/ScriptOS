#!/usr/bin/env python3
import datetime,hashlib,json,os,pathlib,subprocess,re
repo=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS'); out=repo/'target/os-review-20261003/device-irq-dma-runs'; cache=repo/'target/device-irq-dma-root-owned-cargo'; invp=repo/'target/os-review-20261003/device-irq-dma-inventory.json'; inv=json.loads(invp.read_text())
sources=[x['path'] for x in inv['physical_inputs']]
def utc():return datetime.datetime.now(datetime.timezone.utc).isoformat()
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def head():return subprocess.check_output(['git','rev-parse','HEAD'],cwd=repo,text=True).strip()
def state():return {f:sha(repo/f) for f in sources+['Cargo.lock']}
if head()!=inv['repository']['head']:raise SystemExit('HEAD differs from inventory')
if cache.exists():raise SystemExit('owned cache unexpectedly exists')
if any(x.name!='runner.py' for x in out.iterdir()):raise SystemExit('raw directory nonempty')
base=state();pre={'utc':utc(),'head':head(),'source_sha256':base,'inventory_sha256':sha(invp),'cache':str(cache),'cache_initially_absent':True,'expected_groups':inv['available_targeted_test_groups']};(out/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n')
runs=[];stopped=None
for i,g in enumerate(inv['available_targeted_test_groups'],1):
 pkg=g['target'].split()[0];flt=g['cargo_filter'];expected=g['count'];argv=['cargo','test','--locked','--offline','-p',pkg,'--lib',flt,'--','--nocapture','--test-threads=1']
 if head()!=pre['head'] or state()!=base:stopped={'before_command':i,'reason':'HEAD/source changed'};break
 env=os.environ.copy();env['CARGO_TARGET_DIR']=str(cache);start=utc();p=subprocess.run(argv,cwd=repo,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE);end=utc();n=f'{i:02d}';(out/f'{n}.stdout').write_bytes(p.stdout);(out/f'{n}.stderr').write_bytes(p.stderr)
 text=p.stdout.decode(errors='replace');lines=text.splitlines();running=[x for x in lines if x.startswith('running ')];testlines=[x for x in lines if x.startswith('test ') and not x.startswith('test result:')];results=[x for x in lines if x.startswith('test result:')];err=p.stderr.decode(errors='replace').splitlines();bins=[x.strip().removeprefix('Running ').split(' (target/')[0] for x in err if x.startswith('     Running ')]
 selected=int(re.search(r'running (\d+) tests?',running[0]).group(1)) if len(running)==1 and re.search(r'running (\d+) tests?',running[0]) else 0;res=results[0] if len(results)==1 else '';count=lambda pat:int(re.search(pat,res).group(1)) if re.search(pat,res) else 0
 d={'number':i,'package':pkg,'filter':flt,'expected_declared_count':expected,'cwd':str(repo),'argv':argv,'env':{'CARGO_TARGET_DIR':str(cache)},'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_file':f'{n}.stdout','stderr_file':f'{n}.stderr','stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest(),'cargo_binary_lines':bins,'running_lines':running,'test_lines':testlines,'test_names':[x.removeprefix('test ').rsplit(' ... ',1)[0] for x in testlines],'result_lines':results,'selected_count':selected,'passed_count':count(r'(\d+) passed;'),'failed_count':count(r'(\d+) failed;'),'ignored_count':count(r'(\d+) ignored;'),'filtered_count':count(r'(\d+) filtered out')}
 (out/f'{n}.json').write_text(json.dumps(d,indent=2)+'\n');runs.append(d);print(n,pkg,flt,'rc',p.returncode,'selected',selected,'passed',d['passed_count'],'ignored',d['ignored_count'])
 if head()!=pre['head'] or state()!=base:stopped={'after_command':i,'reason':'HEAD/source changed'};break
 if p.returncode or selected!=expected or d['passed_count']!=expected or d['failed_count'] or d['ignored_count']:
  stopped={'after_command':i,'reason':'nonzero RC/count mismatch/failure/ignored; stopped per instruction'};break
post={'utc':utc(),'head':head(),'source_sha256':state(),'cache':str(cache),'cache_exists':cache.exists()};(out/'post-run.json').write_text(json.dumps(post,indent=2)+'\n')
s={'pre':'pre-run.json','post':'post-run.json','requested_groups':len(inv['available_targeted_test_groups']),'executed_groups':len(runs),'selected':sum(x['selected_count'] for x in runs),'passed':sum(x['passed_count'] for x in runs),'failed':sum(x['failed_count'] for x in runs),'ignored':sum(x['ignored_count'] for x in runs),'stopped':stopped};(out/'summary.json').write_text(json.dumps(s,indent=2)+'\n')
