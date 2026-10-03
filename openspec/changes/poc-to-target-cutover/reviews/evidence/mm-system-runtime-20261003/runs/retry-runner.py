#!/usr/bin/env python3
import datetime, hashlib, json, os, pathlib, subprocess, sys
root = pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS')
checkout = pathlib.Path('/Users/lordcasser/.codex/worktrees/mm-runtime-review/ScriptOS')
target = root / 'target/mm-runtime-audit-observation-owned-cargo'
outdir = root / 'target/os-review-20261003/mm-runtime-runs'
inputs = [
    'crates/system-services/src/mm_registry.rs',
    'crates/sos-kernel/src/boot_generation.rs',
    'crates/system-services/Cargo.toml',
    'crates/sos-kernel/Cargo.toml',
    'Cargo.lock',
]
def sha(path):
    h=hashlib.sha256()
    with open(path,'rb') as f:
        for chunk in iter(lambda:f.read(1024*1024),b''): h.update(chunk)
    return h.hexdigest()
def utc(): return datetime.datetime.now(datetime.timezone.utc).isoformat()
if target.exists():
    raise SystemExit(f'owned retry target exists; refusing: {target}')
head=subprocess.check_output(['git','rev-parse','HEAD'],cwd=checkout,text=True).strip()
def source_state(): return {p:sha(checkout/p) for p in inputs}
base={'head':head,'sources_before':source_state(),'target':str(target),'target_initially_absent':True}
(outdir/'retry-pre-run.json').write_text(json.dumps(base,indent=2)+'\n')
commands=[
 ('07','scriptos-system-services','c4-memory-import','mm_registry::tests::review_bulk_profile_second_request_observation'),
 ('08','sos-kernel','formal-c3,c4-memory-import','boot_generation::tests::review_bulk_profile_second_request_observation'),
]
results=[]
for num,pkg,features,flt in commands:
    argv=['cargo','test','--locked','--offline','-p',pkg,'--lib','--features',features,flt,'--','--exact','--nocapture','--test-threads=1']
    env=os.environ.copy()
    env.update({'CARGO_TARGET_DIR':str(target),'RUST_MIN_STACK':'67108864'})
    start=utc()
    proc=subprocess.run(argv,cwd=checkout,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
    end=utc()
    stdout_name=f'{num}.stdout'; stderr_name=f'{num}.stderr'
    (outdir/stdout_name).write_bytes(proc.stdout); (outdir/stderr_name).write_bytes(proc.stderr)
    meta={'number':int(num),'cwd':str(checkout),'argv':argv,'env':{'CARGO_TARGET_DIR':str(target),'RUST_MIN_STACK':'67108864'},'start_utc':start,'end_utc':end,'rc':proc.returncode,'stdout_file':stdout_name,'stderr_file':stderr_name,'stdout_sha256':hashlib.sha256(proc.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(proc.stderr).hexdigest()}
    (outdir/f'{num}.json').write_text(json.dumps(meta,indent=2)+'\n')
    text=proc.stdout.decode(errors='replace')
    meta['running_line']=next((x for x in text.splitlines() if x.startswith('running ')),None)
    meta['result_line']=next((x for x in text.splitlines() if x.startswith('test result:')),None)
    meta['matched_test_lines']=[x for x in text.splitlines() if x.startswith('test ') and 'review_bulk_profile_second_request_observation' in x]
    results.append(meta)
    print(f'{num}: rc={proc.returncode} {meta["running_line"]} {meta["result_line"]}')
post={'head':subprocess.check_output(['git','rev-parse','HEAD'],cwd=checkout,text=True).strip(),'sources_after':source_state(),'target':str(target),'target_exists':target.exists()}
(outdir/'retry-post-run.json').write_text(json.dumps(post,indent=2)+'\n')
summary={'preflight':'observation-retry-preflight.json','pre':base,'runs':results,'post':post,'all_expected_selected':all(r['running_line']=='running 1 test' and len(r['matched_test_lines'])==1 for r in results)}
(outdir/'retry-summary.json').write_text(json.dumps(summary,indent=2)+'\n')
