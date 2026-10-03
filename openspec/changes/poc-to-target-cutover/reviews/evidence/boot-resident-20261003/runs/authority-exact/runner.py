#!/usr/bin/env python3
import datetime, hashlib, json, os, pathlib, subprocess
root=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS'); ev=root/'target/os-review-20261003/boot-resident-test-evidence/authority-exact'; cargo_target=root/'target/boot-resident-audit-owned-cargo'
items=[
 ('lifecycle::tests::initial_mapping_slots_are_real_capacity_and_block_ambient_mutation','crates/sos-kernel/src/lifecycle.rs',35508),
 ('lifecycle::tests::mapping_record_becomes_live_only_after_every_prepared_page_commits','crates/sos-kernel/src/lifecycle.rs',35573),
 ('lifecycle::tests::live_initial_mapping_removal_is_exact_abortable_and_publishes_record_last','crates/sos-kernel/src/lifecycle.rs',35619),
 ('lifecycle::tests::boot_capacity_abort_returns_the_exact_token_on_preflight_failure','crates/sos-kernel/src/lifecycle.rs',37374),
 ('fault::tests::boot_materializing_abort_requires_exact_scrub_and_advances_generation','crates/sos-kernel/src/fault.rs',14889),
 ('vm::tests::wrong_resident_bind_returns_the_linear_reservation_for_abort','crates/sos-kernel/src/vm.rs',4356),
 ('vm::tests::aborting_prepared_mapping_restores_reserved_capacity_and_empty_path','crates/sos-kernel/src/vm.rs',4515),
 ('vm::tests::attachment_exhaustion_does_not_build_an_unreserved_path','crates/sos-kernel/src/vm.rs',4565),
]
files=sorted(set(p for _,p,_ in items)|{'crates/sos-kernel/Cargo.toml','Cargo.lock'})
def utc(): return datetime.datetime.now(datetime.timezone.utc).isoformat(timespec='seconds').replace('+00:00','Z')
def digest(p): return hashlib.sha256((root/p).read_bytes()).hexdigest()
source_decl=[]
for name,path,line in items:
    source_decl.append({'exact_name':name,'file':path,'fn_line':line,'declaration':(root/path).read_text().splitlines()[line-1].strip(),'feature':'formal-c3,c4-memory-import'})
pre={'utc':utc(),'head':subprocess.check_output(['git','rev-parse','HEAD'],cwd=root,text=True).strip(),'source_sha256':{p:digest(p) for p in files},'tracked_status':subprocess.check_output(['git','status','--porcelain','--untracked-files=no'],cwd=root,text=True).strip(),'dedicated_target':str(cargo_target),'target_present_reused':cargo_target.exists(),'declarations':source_decl}
(ev/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n')
env=os.environ.copy();env.update({'RUST_MIN_STACK':'67108864','CARGO_TARGET_DIR':str(cargo_target)})
records=[]
for i,(name,path,line) in enumerate(items,1):
    argv=['cargo','test','-p','sos-kernel','--lib','--features','formal-c3,c4-memory-import',name,'--','--exact','--test-threads=1']
    start=utc();p=subprocess.run(argv,cwd=root,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE);end=utc()
    out=f'{i:02d}.stdout';err=f'{i:02d}.stderr';(ev/out).write_bytes(p.stdout);(ev/err).write_bytes(p.stderr)
    rec={'number':i,'argv':argv,'cwd':str(root),'env':{'RUST_MIN_STACK':env['RUST_MIN_STACK'],'CARGO_TARGET_DIR':env['CARGO_TARGET_DIR']},'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_file':out,'stderr_file':err,'stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest(),'expected_exact_test':name}
    (ev/f'{i:02d}.json').write_text(json.dumps(rec,indent=2)+'\n');records.append(rec)
    if p.returncode: break
post={'utc':utc(),'head':subprocess.check_output(['git','rev-parse','HEAD'],cwd=root,text=True).strip(),'source_sha256':{p:digest(p) for p in files},'tracked_status':subprocess.check_output(['git','status','--porcelain','--untracked-files=no'],cwd=root,text=True).strip(),'target_exists':cargo_target.exists()}
(ev/'post-run.json').write_text(json.dumps(post,indent=2)+'\n');(ev/'commands.json').write_text(json.dumps(records,indent=2)+'\n')
print(json.dumps({'commands':records,'post':post},indent=2))
