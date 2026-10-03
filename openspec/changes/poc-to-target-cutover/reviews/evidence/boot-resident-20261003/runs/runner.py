#!/usr/bin/env python3
import datetime, hashlib, json, os, pathlib, subprocess, sys
root = pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS')
evidence = root / 'target/os-review-20261003/boot-resident-test-evidence'
target = root / 'target/boot-resident-audit-owned-cargo'
files = ['crates/sos-kernel/src/boot_materializer.rs', 'crates/sos-kernel/src/boot_resident_gateway.rs', 'crates/sos-kernel/Cargo.toml', 'Cargo.lock']
def utc(): return datetime.datetime.now(datetime.timezone.utc).isoformat(timespec='seconds').replace('+00:00','Z')
def sha(path): return hashlib.sha256((root/path).read_bytes()).hexdigest()
def record_hashes(): return {p:sha(p) for p in files}
if target.exists():
    raise SystemExit('refusing: dedicated Cargo target already exists')
start_state = {'utc':utc(), 'head':subprocess.check_output(['git','rev-parse','HEAD'],cwd=root,text=True).strip(), 'source_sha256':record_hashes(), 'target_absent':True}
(evidence/'pre-run.json').write_text(json.dumps(start_state,indent=2)+'\n')
env = os.environ.copy()
env.update({'RUST_MIN_STACK':'67108864','CARGO_TARGET_DIR':str(target)})
commands = [
 ['cargo','test','-p','sos-kernel','--lib','--features','formal-c3,c4-memory-import','boot_resident_gateway::tests::','--','--test-threads=1'],
 ['cargo','test','-p','sos-kernel','--lib','--features','formal-c3,c4-memory-import','boot_materializer::resident_budget_tests::','--','--test-threads=1'],
]
results=[]
for i,argv in enumerate(commands,1):
    begin=utc()
    p=subprocess.run(argv,cwd=root,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
    end=utc()
    (evidence/f'{i:02d}.stdout').write_bytes(p.stdout)
    (evidence/f'{i:02d}.stderr').write_bytes(p.stderr)
    meta={'number':i,'argv':argv,'cwd':str(root),'env':{'RUST_MIN_STACK':env['RUST_MIN_STACK'],'CARGO_TARGET_DIR':env['CARGO_TARGET_DIR']},'start_utc':begin,'end_utc':end,'rc':p.returncode,'stdout_file':f'{i:02d}.stdout','stderr_file':f'{i:02d}.stderr','stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest()}
    (evidence/f'{i:02d}.json').write_text(json.dumps(meta,indent=2)+'\n')
    results.append(meta)
    if p.returncode:
        break
end_state={'utc':utc(),'head':subprocess.check_output(['git','rev-parse','HEAD'],cwd=root,text=True).strip(),'source_sha256':record_hashes(),'tracked_status':subprocess.check_output(['git','status','--porcelain','--untracked-files=no'],cwd=root,text=True).strip(),'target_exists':target.exists()}
(evidence/'post-run.json').write_text(json.dumps(end_state,indent=2)+'\n')
(evidence/'commands.json').write_text(json.dumps(results,indent=2)+'\n')
print(json.dumps({'commands':results,'post':end_state},indent=2))
