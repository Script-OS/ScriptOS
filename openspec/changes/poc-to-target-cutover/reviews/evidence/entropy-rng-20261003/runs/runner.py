#!/usr/bin/env python3
import datetime,hashlib,json,os,pathlib,subprocess
repo=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS'); out=repo/'target/os-review-20261003/entropy-rng-runs'; cache=repo/'target/entropy-rng-root-owned-cargo'; inventory_path=repo/'target/os-review-20261003/entropy-rng-inventory.json'; inv=json.loads(inventory_path.read_text())
inputs=[x['path'] for x in inv['physical_inputs']]+['Cargo.lock']
def utc():return datetime.datetime.now(datetime.timezone.utc).isoformat()
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def head():return subprocess.check_output(['git','rev-parse','HEAD'],cwd=repo,text=True).strip()
def state():return {x:sha(repo/x) for x in inputs}
if head()!=inv['repository']['head']:raise SystemExit('HEAD differs from inventory baseline')
if cache.exists():raise SystemExit(f'owned cache already exists: {cache}')
if any(x.name!='runner.py' for x in out.iterdir()):raise SystemExit('evidence dir nonempty; refusing overwrite')
base_state=state(); pre={'utc':utc(),'head':head(),'input_sha256':base_state,'inventory_sha256':sha(inventory_path),'cache':str(cache),'cache_initially_absent':True,'declared_tests':inv['test_declarations']};(out/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n')
cmds=[
 ('01',['cargo','test','--locked','--offline','-p','entropy-core','--lib','--','--nocapture','--test-threads=1']),
 ('02',['cargo','test','--locked','--offline','-p','shared','--lib','random_service::tests::']),
 ('03',['cargo','test','--locked','--offline','-p','shared','--lib','entropy_source::tests::']),
 ('04',['cargo','test','--locked','--offline','-p','scriptos-system-services','--bin','scriptos-entropy']),
 ('05',['cargo','test','--locked','--offline','-p','scriptos-system-services','--lib','tests::bootstrap_retry_']),
 ('06',['cargo','test','--locked','--offline','-p','scriptos-system-services','--lib','tests::rng_completion_']),
]
runs=[];stopped=None
for num,argv in cmds:
 if head()!=pre['head'] or state()!=base_state:
  stopped={'before_command':num,'reason':'HEAD or source/inventory input changed'};break
 env=os.environ.copy();env['CARGO_TARGET_DIR']=str(cache);start=utc();p=subprocess.run(argv,cwd=repo,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE);end=utc()
 (out/f'{num}.stdout').write_bytes(p.stdout);(out/f'{num}.stderr').write_bytes(p.stderr)
 text=p.stdout.decode(errors='replace');lines=text.splitlines();testlines=[x for x in lines if x.startswith('test ') and not x.startswith('test result:')];results=[x for x in lines if x.startswith('test result:')];running=[x for x in lines if x.startswith('running ')]
 # Cargo may run one or more binaries; pair stdout blocks with Running binary lines in stderr.
 err=p.stderr.decode(errors='replace').splitlines(); bins=[x.strip().removeprefix('Running ').split(' (target/')[0] for x in err if x.startswith('     Running ')]
 blocks=[];b=None
 for line in lines:
  if line.startswith('running '):
   if b:blocks.append(b)
   b={'running':line,'tests':[],'result':None}
  elif b and line.startswith('test result:'):b['result']=line;blocks.append(b);b=None
  elif b and line.startswith('test '):b['tests'].append(line)
 if b:blocks.append(b)
 for j,block in enumerate(blocks):
  m=__import__('re').search(r'running (\d+) tests?',block['running']);res=block['result'] or ''; import re
  def count(pat):
   x=re.search(pat,res);return int(x.group(1)) if x else 0
  block['binary']=bins[j] if j<len(bins) else f'UNMAPPED-BINARY-{j+1}'
  block['selected_count']=int(m.group(1)) if m else 0;block['passed_count']=count(r'(\d+) passed;');block['failed_count']=count(r'(\d+) failed;');block['ignored_count']=count(r'(\d+) ignored;');block['filtered_count']=count(r'(\d+) filtered out');block['test_names']=[x.removeprefix('test ').rsplit(' ... ',1)[0] for x in block['tests']]
 d={'number':num,'cwd':str(repo),'argv':argv,'env':{'CARGO_TARGET_DIR':str(cache)},'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_file':f'{num}.stdout','stderr_file':f'{num}.stderr','stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest(),'running_lines':running,'test_lines':testlines,'result_lines':results,'binaries':blocks,'source_sha256_after':state(),'head_after':head()}
 d['selected_count']=sum(b['selected_count'] for b in blocks);d['passed_count']=sum(b['passed_count'] for b in blocks);d['failed_count']=sum(b['failed_count'] for b in blocks)
 (out/f'{num}.json').write_text(json.dumps(d,indent=2)+'\n');runs.append(d);print(num,'rc',p.returncode,'selected',d['selected_count'],'passed',d['passed_count'],'failed',d['failed_count'])
 if head()!=pre['head'] or state()!=base_state:stopped={'after_command':num,'reason':'HEAD or source/inventory input changed'};break
 if p.returncode!=0 or d['selected_count']==0 or d['failed_count']!=0 or d['passed_count']!=d['selected_count']:
  stopped={'after_command':num,'reason':'nonzero RC, zero selection, or selected test failure; subsequent commands stopped'};break
post={'utc':utc(),'head':head(),'input_sha256':state(),'cache':str(cache),'cache_exists':cache.exists()};(out/'post-run.json').write_text(json.dumps(post,indent=2)+'\n')
summary={'pre':'pre-run.json','post':'post-run.json','requested_commands':len(cmds),'executed_commands':len(runs),'selected':sum(x['selected_count'] for x in runs),'passed':sum(x['passed_count'] for x in runs),'failed':sum(x['failed_count'] for x in runs),'stopped':stopped};(out/'summary.json').write_text(json.dumps(summary,indent=2)+'\n')
