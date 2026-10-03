#!/usr/bin/env python3
import datetime,hashlib,json,os,pathlib,shutil,subprocess
root=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS'); ev=root/'target/os-review-20261003/mm-handoff-runs'; own=root/'target/mm-handoff-audit-owned-cargo'
HEAD='1d2d4685bdfa3e247ba9655633e3e24a280a23a6'
inputs=['crates/sos-kernel/src/boot_memory_handoff.rs','crates/sos-kernel/src/boot_import_window.rs','crates/sos-kernel/src/boot_generation.rs','crates/sos-kernel/src/boot_runtime.rs','crates/sos-kernel/src/production_runtime.rs','crates/sos-kernel/src/boot_materializer.rs','crates/sos-kernel/src/boot_generation_ledger.rs','crates/system-services/src/mm_registry.rs','crates/system-services/src/mm_registry_anonymous_tests.rs','crates/shared/src/boot_memory_import.rs','crates/sos-kernel/Cargo.toml','crates/system-services/Cargo.toml','crates/shared/Cargo.toml','Cargo.lock']
tests=[
('sos-kernel','formal-c3,c4-memory-import','boot_memory_handoff::tests::unarmed_and_wrong_binding_are_rejected_without_mutation','crates/sos-kernel/src/boot_memory_handoff.rs',1197),
('sos-kernel','formal-c3,c4-memory-import','boot_memory_handoff::tests::actual_start_fact_sequence_is_bound_only_by_commit','crates/sos-kernel/src/boot_memory_handoff.rs',1221),
('sos-kernel','formal-c3,c4-memory-import','boot_memory_handoff::tests::import_operation_is_authority_derived_and_commit_permanently_stales_object','crates/sos-kernel/src/boot_memory_handoff.rs',1257),
('sos-kernel','formal-c3,c4-memory-import','boot_memory_handoff::tests::retain_is_denied_and_exact_release_advances_generation','crates/sos-kernel/src/boot_memory_handoff.rs',1302),
('sos-kernel','formal-c3,c4-memory-import','boot_memory_handoff::tests::boot_router_never_sends_handoff_to_generic_objects','crates/sos-kernel/src/boot_memory_handoff.rs',1334),
('sos-kernel','formal-c3,c4-memory-import','boot_import_window::tests::sealed_window_is_ro_nx_late_bound_and_closed_before_recycle','crates/sos-kernel/src/boot_import_window.rs',1880),
('shared','c4-memory-import','boot_memory_import::tests::canonical_stream_is_exact_and_indexable','crates/shared/src/boot_memory_import.rs',1647),
('shared','c4-memory-import','boot_memory_import::tests::cross_record_drift_fails_even_with_a_recomputed_transfer_digest','crates/shared/src/boot_memory_import.rs',1737),
('scriptos-system-services','c4-memory-import','mm_registry::tests::candidate_owns_records_and_activation_is_monotonic','crates/system-services/src/mm_registry.rs',1866),
('scriptos-system-services','c4-memory-import','mm_registry::tests::c4_stage_rejects_child_or_workspace_exhaustion_without_publishing_records','crates/system-services/src/mm_registry.rs',2402),
('scriptos-system-services','c4-memory-import','mm_registry::anonymous::tests::reservation_uses_imported_identity_and_original_layout_with_guard_charge','crates/system-services/src/mm_registry_anonymous_tests.rs',267),
('sos-kernel','formal-c3,c4-memory-import','boot_generation::tests::production_resident_commit_and_freeze_reach_roots_materialized','crates/sos-kernel/src/boot_generation.rs',17319),
('sos-kernel','formal-c3,c4-memory-import','boot_generation::tests::production_mm_ready_activates_root_pinned_memory_control','crates/sos-kernel/src/boot_generation.rs',18628),
('sos-kernel','formal-c3,c4-memory-import','boot_generation::tests::production_mm_ready_wakes_exact_pm_wait_once','crates/sos-kernel/src/boot_generation.rs',19024),
]
def utc():return datetime.datetime.now(datetime.timezone.utc).isoformat(timespec='seconds').replace('+00:00','Z')
def sha(p):return hashlib.sha256((root/p).read_bytes()).hexdigest()
def source_state():return {p:sha(p) for p in inputs}
def run_output(argv):return subprocess.run(argv,cwd=root,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
if own.exists(): raise SystemExit('refusing: owned CARGO_TARGET_DIR unexpectedly exists')
env=os.environ.copy();env.update({'CARGO_TARGET_DIR':str(own),'RUST_MIN_STACK':'67108864'})
pre={'utc':utc(),'expected_head':HEAD,'cargo_version':subprocess.check_output(['cargo','--version'],text=True).strip(),'rustc_version':subprocess.check_output(['rustc','--version'],text=True).strip(),'disk_before':subprocess.check_output(['df','-h','target'],text=True).strip(),'owned_target_initially_absent':True,'source_sha256':source_state(),'environment_allowlist':{'CARGO_TARGET_DIR':env['CARGO_TARGET_DIR'],'RUST_MIN_STACK':env['RUST_MIN_STACK'],'offline':True,'locked':True},'test_declarations':[{'package':pkg,'features':feat,'exact_name':name,'source_file':path,'fn_line':line,'declaration':(root/path).read_text().splitlines()[line-1].strip()} for pkg,feat,name,path,line in tests]}
(ev/'pre-run.json').write_text(json.dumps(pre,indent=2,ensure_ascii=False)+'\n')
records=[]
for i,(pkg,feat,name,path,line) in enumerate(tests,1):
 argv=['cargo','test','--locked','--offline','-p',pkg,'--lib','--features',feat,name,'--','--exact','--test-threads=1']
 start=utc();p=run_output(argv);end=utc();stem=f'{i:02d}'
 (ev/f'{stem}.stdout').write_bytes(p.stdout);(ev/f'{stem}.stderr').write_bytes(p.stderr)
 rec={'number':i,'package':pkg,'feature_set':feat,'exact_test':name,'source_file':path,'fn_line':line,'argv':argv,'cwd':str(root),'env':{'CARGO_TARGET_DIR':env['CARGO_TARGET_DIR'],'RUST_MIN_STACK':env['RUST_MIN_STACK']},'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_file':f'{stem}.stdout','stderr_file':f'{stem}.stderr','stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest()}
 (ev/f'{stem}.json').write_text(json.dumps(rec,indent=2,ensure_ascii=False)+'\n');records.append(rec)
post={'utc':utc(),'expected_head':HEAD,'source_sha256':source_state(),'owned_target_exists':own.exists(),'tracked_status_not_collected':'Git was not invoked per instruction','disk_after':subprocess.check_output(['df','-h','target'],text=True).strip()}
(ev/'post-run.json').write_text(json.dumps(post,indent=2,ensure_ascii=False)+'\n');(ev/'commands.json').write_text(json.dumps(records,indent=2,ensure_ascii=False)+'\n')
print(json.dumps({'commands':records,'post':post},indent=2,ensure_ascii=False))
