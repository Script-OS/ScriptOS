#!/usr/bin/env python3
import datetime,hashlib,json,os,pathlib,subprocess
root=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS');wt=pathlib.Path('/Users/lordcasser/.codex/worktrees/mm-runtime-review/ScriptOS');ev=root/'target/os-review-20261003/mm-runtime-runs';own=root/'target/mm-runtime-audit-owned-cargo'
rel_inputs=['crates/system-services/src/mm_registry.rs','crates/sos-kernel/src/memory_control.rs','crates/sos-kernel/src/boot_generation.rs','crates/system-services/Cargo.toml','crates/sos-kernel/Cargo.toml','Cargo.lock']
expected_head='277731d4afc15872a4e798809cbfee8bfc568925'
commands=[
('root','scriptos-system-services',['cargo','test','--locked','--offline','-p','scriptos-system-services','--lib','--features','c4-memory-import','mm_registry::tests::','--','--test-threads=1'],False),
('root','sos-kernel',['cargo','test','--locked','--offline','-p','sos-kernel','--lib','--features','formal-c3,c4-memory-import','memory_control::tests::active_dispatch_projects_observes_cancels_and_acknowledges_exact_reservation','--','--exact','--test-threads=1'],False),
('root','sos-kernel',['cargo','test','--locked','--offline','-p','sos-kernel','--lib','--features','formal-c3,c4-memory-import','boot_generation::tests::production_bulk_window_publish_is_atomic_and_exactly_replayable','--','--exact','--test-threads=1'],False),
('root','sos-kernel',['cargo','test','--locked','--offline','-p','sos-kernel','--lib','--features','formal-c3,c4-memory-import','boot_generation::tests::production_driver_maps_mmio_from_layout_reservation_without_ready','--','--exact','--test-threads=1'],False),
('worktree','scriptos-system-services',['cargo','test','--locked','--offline','-p','scriptos-system-services','--lib','--features','c4-memory-import','mm_registry::tests::review_bulk_profile_second_request_observation','--','--exact','--nocapture','--test-threads=1'],True),
('worktree','sos-kernel',['cargo','test','--locked','--offline','-p','sos-kernel','--lib','--features','formal-c3,c4-memory-import','boot_generation::tests::review_bulk_profile_second_request_observation','--','--exact','--nocapture','--test-threads=1'],True),
]
def utc():return datetime.datetime.now(datetime.timezone.utc).isoformat(timespec='seconds').replace('+00:00','Z')
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest() if p.exists() else None
def snapshot(checkout):
 d={}
 for r in rel_inputs:d[r]=sha(checkout/r)
 return d
def git(checkout,*args):return subprocess.check_output(['git','-C',str(checkout),*args],text=True).strip()
if own.exists():raise SystemExit('refusing: owned target unexpectedly exists')
for c in (root,wt):
 if git(c,'rev-parse','HEAD')!=expected_head:raise SystemExit(f'HEAD mismatch in {c}')
# Save only the authorized test-only worktree diff as provenance.
diff=subprocess.check_output(['git','-C',str(wt),'diff','--binary','--','crates/system-services/src/mm_registry.rs','crates/sos-kernel/src/boot_generation.rs'])
(ev/'worktree-review-tests.patch').write_bytes(diff)
pre={'utc':utc(),'expected_head':expected_head,'checkouts':{'root':str(root),'worktree':str(wt)},'head_before':{'root':git(root,'rev-parse','HEAD'),'worktree':git(wt,'rev-parse','HEAD')},'source_sha256_before':{'root':snapshot(root),'worktree':snapshot(wt)},'worktree_changed_paths':git(wt,'diff','--name-only').splitlines(),'worktree_added_review_test_names':['mm_registry::tests::review_bulk_profile_second_request_observation','boot_generation::tests::review_bulk_profile_second_request_observation'],'target_initially_absent':True,'disk_before':subprocess.check_output(['df','-h',str(root/'target')],text=True).strip(),'toolchain':{'rustc':subprocess.check_output(['rustc','--version'],text=True).strip(),'cargo':subprocess.check_output(['cargo','--version'],text=True).strip()},'environment_allowlist':{'CARGO_TARGET_DIR':str(own),'RUST_MIN_STACK':'67108864','cargo_locked':True,'cargo_offline':True}}
(ev/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n')
env=os.environ.copy();env.update({'CARGO_TARGET_DIR':str(own),'RUST_MIN_STACK':'67108864'})
records=[];compile_fail_checkout_packages=set()
for i,(where,pkg,argv,diagnostic) in enumerate(commands,1):
 checkout=root if where=='root' else wt
 if (where,pkg) in compile_fail_checkout_packages:
  rec={'number':i,'checkout':where,'package':pkg,'argv':argv,'skipped':True,'skip_reason':'prior command for same checkout/package failed during compilation; avoid repeating identical failed compile'}
  (ev/f'{i:02d}.json').write_text(json.dumps(rec,indent=2)+'\n');records.append(rec);continue
 start=utc();p=subprocess.run(argv,cwd=checkout,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE);end=utc();n=f'{i:02d}';(ev/f'{n}.stdout').write_bytes(p.stdout);(ev/f'{n}.stderr').write_bytes(p.stderr)
 rec={'number':i,'checkout':where,'cwd':str(checkout),'package':pkg,'argv':argv,'env':{'CARGO_TARGET_DIR':str(own),'RUST_MIN_STACK':'67108864'},'start_utc':start,'end_utc':end,'rc':p.returncode,'diagnostic_observation':diagnostic,'stdout_file':f'{n}.stdout','stderr_file':f'{n}.stderr','stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest()}
 (ev/f'{n}.json').write_text(json.dumps(rec,indent=2)+'\n');records.append(rec)
 text=(p.stdout+p.stderr).decode(errors='replace')
 if p.returncode and any(marker in text for marker in ('could not compile','error[E','failed to compile')):compile_fail_checkout_packages.add((where,pkg))
post={'utc':utc(),'head_after':{'root':git(root,'rev-parse','HEAD'),'worktree':git(wt,'rev-parse','HEAD')},'source_sha256_after':{'root':snapshot(root),'worktree':snapshot(wt)},'target_exists':own.exists(),'disk_after':subprocess.check_output(['df','-h',str(root/'target')],text=True).strip(),'root_status_summary':git(root,'status','--porcelain').splitlines(),'worktree_status_summary':git(wt,'status','--porcelain').splitlines()}
(ev/'post-run.json').write_text(json.dumps(post,indent=2)+'\n');(ev/'commands.json').write_text(json.dumps(records,indent=2)+'\n');print(json.dumps({'commands':records,'post':post},indent=2))
