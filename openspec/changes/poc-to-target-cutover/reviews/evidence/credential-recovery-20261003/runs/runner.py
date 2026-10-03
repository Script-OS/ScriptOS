#!/usr/bin/env python3
"""Run the eight preselected credential-recovery host test commands serially."""
import datetime
import hashlib
import json
import os
import pathlib
import subprocess

ROOT = pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS')
OUT = ROOT / 'target/os-review-20261003/credential-recovery-checks'
TARGET = ROOT / 'target/credential-recovery-audit-owned-cargo'
FILES = [
    'Cargo.lock', 'crates/shared/Cargo.toml',
    'crates/shared/src/credential_record.rs', 'crates/shared/src/credential_enrollment.rs',
    'crates/shared/src/identity_creation.rs', 'crates/shared/src/credential_boot.rs',
    'crates/shared/tests/credential_record.rs', 'crates/shared/tests/credential_enrollment.rs',
    'crates/shared/tests/credential_identity_binding.rs', 'crates/shared/tests/credential_boot.rs',
    'crates/system-services/Cargo.toml', 'crates/system-services/src/credential_recovery.rs',
    'crates/system-services/src/credential_recovery_tests.rs',
    'crates/system-services/src/credential_runtime.rs',
    'crates/system-services/src/credential_runtime_tests.rs',
    'crates/packaging/Cargo.toml', 'crates/packaging/src/credential_root.rs',
    'crates/packaging/src/credential_root_tests.rs',
    'crates/packaging/tests/credential_enrollment_durable.rs',
]
COMMANDS = [
    ['cargo','test','-p','shared','--features','boot-handoff,raw-store-format','--test','credential_record','--','--nocapture'],
    ['cargo','test','-p','shared','--features','boot-handoff,raw-store-format','--test','credential_enrollment','--','--nocapture'],
    ['cargo','test','-p','shared','--features','boot-handoff,raw-store-format','--test','credential_identity_binding','--','--nocapture'],
    ['cargo','test','-p','shared','--features','boot-handoff,raw-store-format','--test','credential_boot','--','--nocapture'],
    ['cargo','test','-p','scriptos-system-services','--lib','credential_recovery::tests::','--','--nocapture'],
    ['cargo','test','-p','scriptos-system-services','--lib','credential_runtime::tests::','--','--nocapture'],
    ['cargo','test','-p','packaging','--test','credential_enrollment_durable','--','--nocapture'],
    ['cargo','test','-p','packaging','--lib','credential_root::tests::','--','--nocapture'],
]

def utc():
    return datetime.datetime.now(datetime.timezone.utc).isoformat()

def sha(path):
    try:
        return hashlib.sha256((ROOT / path).read_bytes()).hexdigest()
    except FileNotFoundError:
        return None

def capture(argv):
    return subprocess.run(argv, cwd=ROOT, text=True, capture_output=True, check=False)

if TARGET.exists():
    raise SystemExit(f'STOP: dedicated target unexpectedly exists: {TARGET}')
head_before = capture(['git','rev-parse','HEAD']).stdout.strip()
if head_before != 'e20740efc55f5a0ef5e3bed14fcf189632c7a6da':
    raise SystemExit(f'STOP: unexpected HEAD: {head_before}')
env = os.environ.copy()
env['CARGO_TARGET_DIR'] = str(TARGET)
env['RUST_MIN_STACK'] = '67108864'
allowlist = {key: env[key] for key in ('CARGO_TARGET_DIR','RUST_MIN_STACK','CARGO_HOME','RUSTUP_HOME','RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS') if key in env}
du = subprocess.run(['du','-sk',str(TARGET)],cwd=ROOT,text=True,capture_output=True,check=False)
(OUT / 'initial-target-du.stdout').write_text(du.stdout)
(OUT / 'initial-target-du.stderr').write_text(du.stderr)
(OUT / 'initial-target-du.meta').write_text(json.dumps({'utc':utc(),'argv':['du','-sk',str(TARGET)],'rc':du.returncode,'expected_absent':True},indent=2)+'\n')

records=[]
for index, argv in enumerate(COMMANDS, 1):
    start = utc()
    result = subprocess.run(argv,cwd=ROOT,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=False)
    end = utc()
    stem=f'{index:02d}'
    (OUT/f'{stem}.stdout').write_bytes(result.stdout)
    (OUT/f'{stem}.stderr').write_bytes(result.stderr)
    records.append({'index':index,'argv':argv,'cwd':str(ROOT),'env':allowlist,'utc_start':start,'utc_end':end,'rc':result.returncode,'stdout_file':f'{stem}.stdout','stderr_file':f'{stem}.stderr','stdout_sha256':hashlib.sha256(result.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(result.stderr).hexdigest()})
    (OUT/f'{stem}.meta.json').write_text(json.dumps(records[-1],indent=2)+'\n')
    if result.returncode != 0:
        # Keep the originally selected sequence deterministic; preserve failure and continue remaining selections.
        pass

head_after = capture(['git','rev-parse','HEAD']).stdout.strip()
status = capture(['git','status','--porcelain','--untracked-files=no']).stdout
after_hashes={path:sha(path) for path in FILES}
before_hashes=json.loads((OUT/'pre-run.json').read_text())['source_sha256']
summary={'utc_completed':utc(),'head_before':head_before,'head_after':head_after,'tracked_status_after':status,'source_sha256_before':before_hashes,'source_sha256_after':after_hashes,'commands':records,'command_count':len(records)}
(OUT/'commands.json').write_text(json.dumps(records,indent=2)+'\n')
(OUT/'runner-final.json').write_text(json.dumps(summary,indent=2)+'\n')
print(json.dumps({'head_before':head_before,'head_after':head_after,'command_count':len(records),'return_codes':[r['rc'] for r in records],'logs_dir':str(OUT)},indent=2))
