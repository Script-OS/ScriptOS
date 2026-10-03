#!/usr/bin/env python3
"""Run only the approved boot trust host-test filters, serially, with raw logs."""
import datetime, hashlib, json, os, pathlib, platform, re, subprocess

ROOT=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS')
OUT=ROOT/'target/os-review-20261003/boot-trust-checks'
TARGET=ROOT/'target/boot-trust-audit-owned-cargo'
BASE='2706a0d70cdd232656a2a61047bf7146b5dcbdc8'
SHARED=[
 ['cargo','test','-p','shared','--lib','--features','machine-generation','boot_slot::tests::','--','--nocapture','--test-threads=1'],
 ['cargo','test','-p','shared','--lib','--features','machine-generation','boot_bundle::tests::','--','--nocapture','--test-threads=1'],
 ['cargo','test','-p','shared','--lib','--features','machine-generation','boot_control::tests::','--','--nocapture','--test-threads=1'],
 ['cargo','test','-p','shared','--lib','--features','machine-generation','machine_generation::tests::','--','--nocapture','--test-threads=1'],
 ['cargo','test','-p','shared','--lib','--features','machine-generation','build_provenance::tests::','--','--nocapture','--test-threads=1'],
]
PACKAGING=[['cargo','test','-p','packaging','--lib','boot_bundle::tests::','--','--nocapture','--test-threads=1']]
BOOT_GEN_NAMES=[
 'exact_receipt_and_all_object_digests_verify',
 'receipt_cannot_be_replayed_over_different_bytes_length_or_sequence',
 'equal_shaped_but_wrong_receipt_digest_fails_constant_time_gate',
 'object_tamper_is_distinct_from_receipt_tamper',
 'root_abi_is_checked_after_authenticated_object_closure',
 'materialization_source_requires_the_exact_live_source_lease',
 'production_boot_producer_rejects_source_bytes_that_do_not_match_presented_digest',
]
KERNEL=[['cargo','test','-p','sos-kernel','--lib','--features','formal-c3,c4-memory-import',f'boot_generation::tests::{name}','--','--exact','--nocapture','--test-threads=1'] for name in BOOT_GEN_NAMES]
COMMANDS=SHARED+PACKAGING+KERNEL
FILES=[
 'Cargo.lock','crates/shared/Cargo.toml','crates/shared/src/lib.rs','crates/shared/src/boot_slot.rs','crates/shared/src/boot_bundle.rs','crates/shared/src/boot_control.rs','crates/shared/src/machine_generation.rs','crates/shared/src/build_provenance.rs',
 'crates/packaging/Cargo.toml','crates/packaging/src/lib.rs','crates/packaging/src/boot_bundle.rs',
 'crates/sos-kernel/Cargo.toml','crates/sos-kernel/src/lib.rs','crates/sos-kernel/src/boot_generation.rs','crates/sos-kernel/src/boot_generation_ledger.rs','crates/sos-kernel/src/boot_import_window.rs','crates/sos-kernel/src/boot_layout.rs','crates/sos-kernel/src/boot_machine_facets.rs','crates/sos-kernel/src/boot_materializer.rs','crates/sos-kernel/src/boot_memory_handoff.rs',
 'crates/hivebase/Cargo.toml','crates/hivebase/src/lib.rs','crates/hivebase/src/boot_store.rs','crates/hivebase/src/boot_kernel.rs','crates/hivebase/src/boot_kernel_entry.S','crates/hivebase/src/boot_private_handoff.rs',
]
def utc(): return datetime.datetime.now(datetime.timezone.utc).isoformat()
def cmd(a,**kwargs): return subprocess.run(a,cwd=ROOT,text=True,capture_output=True,check=False,**kwargs)
def sha_path(p): return hashlib.sha256((ROOT/p).read_bytes()).hexdigest()
def declarations(path):
    lines=(ROOT/path).read_text(encoding='utf-8').splitlines()
    result=[]
    for index,line in enumerate(lines):
        if line.strip()=='#[test]':
            j=index+1
            while j<len(lines) and not lines[j].strip(): j+=1
            if j<len(lines) and re.match(r'\s*fn\s+\w+\s*\(',lines[j]):
                name=re.match(r'\s*fn\s+(\w+)\s*\(',lines[j]).group(1)
                attrs=[]; k=index-1
                while k>=0 and (lines[k].strip().startswith('#[') or not lines[k].strip()):
                    if lines[k].strip(): attrs.insert(0,lines[k].strip())
                    k-=1
                result.append({'name':name,'test_attr_line':index+1,'fn_line':j+1,'attrs':attrs})
    return result

if TARGET.exists(): raise SystemExit(f'STOP target unexpectedly exists: {TARGET}')
OUT.mkdir(parents=True,exist_ok=True)
actual_head=cmd(['git','rev-parse','HEAD']).stdout.strip()
if actual_head!=BASE: raise SystemExit(f'STOP unexpected HEAD: {actual_head}')
missing=[p for p in FILES if not (ROOT/p).is_file()]
if missing: raise SystemExit('STOP missing source inputs: '+', '.join(missing))
versions={key:cmd([key,'--version']).stdout.strip() for key in ('rustc','cargo')}
status=cmd(['git','status','--porcelain','--untracked-files=no']).stdout
env=os.environ.copy(); env['CARGO_TARGET_DIR']=str(TARGET); env['RUST_MIN_STACK']='67108864'
allow={key:env[key] for key in ('CARGO_TARGET_DIR','RUST_MIN_STACK','CARGO_HOME','RUSTUP_HOME','RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS') if key in env}
du=cmd(['du','-sk',str(TARGET)])
(OUT/'initial-target-du.stdout').write_text(du.stdout); (OUT/'initial-target-du.stderr').write_text(du.stderr)
(OUT/'initial-target-du.meta.json').write_text(json.dumps({'utc':utc(),'argv':['du','-sk',str(TARGET)],'rc':du.returncode,'target_initial_absent':True},indent=2)+'\n')
declaration_sources={
 'shared.boot_slot':'crates/shared/src/boot_slot.rs','shared.boot_bundle':'crates/shared/src/boot_bundle.rs','shared.boot_control':'crates/shared/src/boot_control.rs','shared.machine_generation':'crates/shared/src/machine_generation.rs','shared.build_provenance':'crates/shared/src/build_provenance.rs','packaging.boot_bundle':'crates/packaging/src/boot_bundle.rs',
 'hivebase.boot_store':'crates/hivebase/src/boot_store.rs','hivebase.boot_kernel':'crates/hivebase/src/boot_kernel.rs','hivebase.boot_private_handoff':'crates/hivebase/src/boot_private_handoff.rs',
}
decls={key:{'source':path,'test_count':len(declarations(path)),'tests':declarations(path)} for key,path in declaration_sources.items()}
boot_generation_decl=[]
for name in BOOT_GEN_NAMES:
 found=[x for x in declarations('crates/sos-kernel/src/boot_generation.rs') if x['name']==name]
 if len(found)!=1: raise SystemExit(f'STOP expected one boot_generation test declaration for {name}; found {len(found)}')
 boot_generation_decl.extend(found)
selected_counts={'shared.boot_slot':5,'shared.boot_bundle':7,'shared.boot_control':5,'shared.machine_generation':11,'shared.build_provenance':2,'packaging.boot_bundle':4,'sos-kernel.boot_generation_exact':7}
pre={'utc':utc(),'baseline_head':BASE,'head_before':actual_head,'rustc':versions['rustc'],'cargo':versions['cargo'],'host_uname_m':platform.machine(),'tracked_status_before':status,'target':str(TARGET),'target_initial_absent':True,'initial_du_rc':du.returncode,'env_allowlist':allow,'commands':COMMANDS,'command_count':len(COMMANDS),'source_sha256':{p:sha_path(p) for p in FILES},'features':{'shared':'machine-generation implies platform-resource + boot-auth; boot-auth implies boot-handoff','packaging':'Cargo.toml dependency enables shared/machine-generation transitively; no explicit feature needed','sos-kernel':'formal-c3,c4-memory-import exactly as requested'},'selected_static_counts':selected_counts,'static_test_count':sum(selected_counts.values()),'declarations':decls,'boot_generation_exact_declarations':boot_generation_decl,'hivebase_host_candidates':{'boot_store':12,'boot_kernel':4,'boot_private_handoff':10,'status':'not selected for execution: hivebase lib unconditionally includes boot_kernel.rs, whose line 44 expands RV64 boot_kernel_entry.S without target_arch cfg; on this arm64 host the RV64 assembly is a structural host-compile blocker. This is a source-based assessment, not an observed assembler failure.'}}
(OUT/'pre-run.json').write_text(json.dumps(pre,ensure_ascii=False,indent=2)+'\n')
records=[]
for i,argv in enumerate(COMMANDS,1):
    start=utc(); result=subprocess.run(argv,cwd=ROOT,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=False); end=utc()
    stem=f'{i:02d}'; (OUT/f'{stem}.stdout').write_bytes(result.stdout); (OUT/f'{stem}.stderr').write_bytes(result.stderr)
    rec={'index':i,'argv':argv,'cwd':str(ROOT),'env':allow,'utc_start':start,'utc_end':end,'rc':result.returncode,'stdout_file':stem+'.stdout','stderr_file':stem+'.stderr','stdout_sha256':hashlib.sha256(result.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(result.stderr).hexdigest()}
    records.append(rec); (OUT/f'{stem}.meta.json').write_text(json.dumps(rec,indent=2)+'\n')
head_after=cmd(['git','rev-parse','HEAD']).stdout.strip(); status_after=cmd(['git','status','--porcelain','--untracked-files=no']).stdout
after={p:sha_path(p) for p in FILES}
final={'utc':utc(),'head_before':actual_head,'head_after':head_after,'tracked_status_after':status_after,'source_sha256_before':pre['source_sha256'],'source_sha256_after':after,'source_sha256_unchanged':pre['source_sha256']==after,'command_count':len(records),'commands':records}
(OUT/'commands.json').write_text(json.dumps(records,indent=2)+'\n'); (OUT/'runner-final.json').write_text(json.dumps(final,indent=2)+'\n')
print(json.dumps({'head_before':actual_head,'head_after':head_after,'command_count':len(records),'rcs':[x['rc'] for x in records],'evidence':str(OUT)},indent=2))
